//! Materialize a confirmed official core without publishing a server or trusting renderer URLs.
use super::*;

const MOJANG_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const MOJANG_PACKAGES: &str = "https://piston-meta.mojang.com/v1/packages/";

struct LauncherContext {
    sha256: String,
    object: String,
}

fn sha1(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn mojang_object(url: &str) -> Option<&str> {
    let path = url
        .strip_prefix("https://piston-data.mojang.com/v1/objects/")
        .or_else(|| url.strip_prefix("https://launcher.mojang.com/v1/objects/"))?;
    let hash = path.strip_suffix("/server.jar")?;
    sha1(hash).then_some(hash)
}

fn context(hash: &str, url: &str) -> Option<LauncherContext> {
    sha256(hash).then_some(())?;
    Some(LauncherContext {
        sha256: hash.to_ascii_lowercase(),
        object: mojang_object(url)?.to_ascii_lowercase(),
    })
}

fn modern_context(bytes: &[u8], version: &str) -> Option<LauncherContext> {
    let line = std::str::from_utf8(bytes).ok()?;
    let mut fields = line.trim_end_matches(['\r', '\n']).split('\t');
    let hash = fields.next()?;
    let url = fields.next()?;
    let file = fields.next()?;
    if file != format!("mojang_{version}.jar") || fields.next().is_some() {
        return None;
    }
    context(hash, url)
}

fn legacy_context(bytes: &[u8], version: &str) -> Option<LauncherContext> {
    let mut entries = BTreeMap::new();
    for line in std::str::from_utf8(bytes).ok()?.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        let (key, value) = line.split_once('=')?;
        if entries.insert(key, value).is_some() {
            return None;
        }
    }
    if entries.get("version") != Some(&version) {
        return None;
    }
    let url = entries
        .get("sourceUrl")?
        .replacen("https\\://", "https://", 1);
    context(entries.get("originalHash")?, &url)
}

fn launcher_context(path: &Path, profile: &CoreProfile) -> Result<LauncherContext> {
    no_redirect(path)?;
    let mut file = File::open(path).map_err(fail)?;
    let metadata = plugin_descriptor::named_metadata(&mut file, b"META-INF/download-context")
        .ok_or("CoreDownloadUnsupportedLayout")?;
    let parsed = match metadata {
        Some(bytes) => modern_context(&bytes, &profile.minecraft),
        // Older Paperclip builds of Paper and its fork Purpur use the legacy layout.
        None if matches!(profile.family.as_str(), "PAPER" | "PURPUR") => {
            let legacy = plugin_descriptor::named_metadata(&mut file, b"patch.properties")
                .ok_or("CoreDownloadUnsupportedLayout")?;
            legacy.and_then(|bytes| legacy_context(&bytes, &profile.minecraft))
        }
        None => None,
    };
    parsed.ok_or_else(|| "CoreDownloadUnsupportedLayout".into())
}

fn version_metadata_url(manifest: &Value, minecraft: &str) -> Result<String> {
    let versions = manifest["versions"]
        .as_array()
        .ok_or("MojangMetadataUnverified")?;
    let mut matches = versions
        .iter()
        .filter(|entry| entry["id"].as_str() == Some(minecraft));
    let entry = matches.next().ok_or("MojangMetadataUnverified")?;
    if matches.next().is_some() || entry["type"] != "release" {
        return Err("MojangMetadataUnverified".into());
    }
    let hash = entry["sha1"]
        .as_str()
        .filter(|hash| sha1(hash))
        .ok_or("MojangMetadataUnverified")?;
    let url = format!("{MOJANG_PACKAGES}{hash}/{minecraft}.json");
    if entry["url"].as_str() != Some(&url) {
        return Err("MojangMetadataUnverified".into());
    }
    Ok(url)
}

fn mojang_server_download<'a>(version: &'a Value, minecraft: &str, object: &str) -> Result<(&'a str, Option<u64>)> {
    let server = &version["downloads"]["server"];
    let url = server["url"].as_str().ok_or("MojangMetadataUnverified")?;
    if version["id"] != minecraft
        || version["type"] != "release"
        || server["sha1"].as_str() != Some(object)
        || mojang_object(url) != Some(object)
    {
        return Err("MojangMetadataUnverified".into());
    }
    Ok((url, artifact_size(server)))
}

fn verify_mojang_source(
    profile: &CoreProfile,
    context: &LauncherContext,
    agent: &str,
) -> Result<(String, Option<u64>)> {
    let _slot = SourceSlot::acquire()?;
    let manifest = fetch_json(MOJANG_MANIFEST, agent)?;
    let metadata = version_metadata_url(&manifest, &profile.minecraft)?;
    let version = fetch_json(&metadata, agent)?;
    let (url, size) = mojang_server_download(&version, &profile.minecraft, &context.object)?;
    Ok((url.to_owned(), size))
}

type Prepared = PreparedCreation;

/// Reuses a published download directory after checking its files again.
fn reuse(root: &Path, directory: &Path, profile: &CoreProfile, agent: &str) -> Result<Prepared> {
    let _directory = batch_import::hold_directories(root, directory)?;
    let server = directory.join("server.jar");
    let mojang = directory.join("mojang.jar");
    if !verify_cached(&server, &profile.sha256)? {
        return Err("CoreDownloadCacheInvalid".into());
    }
    let context = launcher_context(&server, profile)?;
    verify_mojang_source(profile, &context, agent)?;
    if !verify_cached(&mojang, &context.sha256)? {
        return Err("CoreDownloadCacheInvalid".into());
    }
    Ok((server, Some((mojang, context.sha256))))
}

/// Downloads the Mojang JAR named by the verified core in `scratch`, then
/// publishes `scratch` as the core's download directory.
fn finish_scratch(
    root: &Path,
    scratch: &Path,
    guard: impl Sized,
    profile: &CoreProfile,
    agent: &str,
    progress: &dyn Fn(CreationPhase),
) -> Result<Prepared> {
    let directory = download_directory(root, profile)?;
    let context = launcher_context(&scratch.join("server.jar"), profile)?;
    progress(CreationPhase::DownloadingMojang);
    let (mojang_url, size) = verify_mojang_source(profile, &context, agent)?;
    let report_mojang = |received, total: Option<u64>| if let Some(total) = total {
        progress(CreationPhase::MojangBytes { received, total })
    };
    let scratch_mojang = scratch.join("mojang.jar");
    complete_download(
        download_command(&mojang_url, agent, &scratch_mojang)?,
        &scratch_mojang,
        &context.sha256,
        Some((size, &report_mojang as &dyn Fn(u64, Option<u64>))),
    )?;
    // Windows cannot rename a directory while its no-delete guard is live.
    drop(guard);
    core_maintenance::move_durable(scratch, &directory, false)?;
    Ok((directory.join("server.jar"), Some((directory.join("mojang.jar"), context.sha256))))
}

fn new_scratch(root: &Path) -> Result<PathBuf> {
    let scratch = child_directory(root, "staging")?.join(format!(
        "pending-download-{}-{}",
        std::process::id(),
        clock()
    ));
    fs::create_dir(&scratch).map_err(fail)?;
    Ok(scratch)
}

/// The official MD5 of the Purpur core in a download folder (#144).
const PURPUR_MD5_FILE: &str = "purpur.md5";
const MAX_DOWNLOAD_FOLDERS: usize = 256;

/// The SHA-256 of the download folder that holds the Purpur core with this
/// official MD5. Only the folder's own record names it; the caller still checks
/// the core's SHA-256 and MD5 before using it.
fn stored_purpur(root: &Path, md5: &str) -> Result<Option<String>> {
    let staging = child_directory(root, "staging")?;
    for (index, entry) in fs::read_dir(staging).map_err(fail)?.enumerate() {
        if index >= MAX_DOWNLOAD_FOLDERS {
            break;
        }
        let entry = entry.map_err(fail)?;
        let name = entry.file_name();
        let Some(hash) = name.to_str().and_then(|name| name.strip_prefix("download-")).filter(|hash| {
            hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }) else {
            continue;
        };
        if !entry.file_type().map_err(fail)?.is_dir() {
            continue;
        }
        let record = entry.path().join(PURPUR_MD5_FILE);
        match fs::symlink_metadata(&record) {
            Ok(metadata) if metadata.is_file() && metadata.len() == 32 => {}
            _ => continue,
        }
        if fs::read(&record).map_err(fail)? == md5.as_bytes() {
            return Ok(Some(hash.to_owned()));
        }
    }
    Ok(None)
}

/// Removes a scratch directory this task created, unless it was published.
fn discard_scratch(scratch: &Path) {
    for path in [scratch.join("server.jar"), scratch.join("mojang.jar"), scratch.join(PURPUR_MD5_FILE)] {
        if let Err(error) = fs::remove_file(path) {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("Creation download cleanup failed: {error}");
            }
        }
    }
    if let Err(error) = fs::remove_dir(scratch) {
        if error.kind() != io::ErrorKind::NotFound {
            eprintln!("Creation download staging cleanup failed: {error}");
        }
    }
}

pub(super) fn prepare(
    root: &Path,
    profile: &CoreProfile,
    progress: &dyn Fn(CreationPhase),
) -> Result<Prepared> {
    let agent = configured_paper_user_agent()?;
    let builds = creation_builds(&profile.family, &profile.minecraft, &agent)?;
    let (url, size) = exact_stable_download(&builds, profile)?;
    let directory = download_directory(root, profile)?;
    let _lock = command_lock(root, &format!("download-{}.lock", profile.sha256), false)?;
    if directory.exists() {
        return reuse(root, &directory, profile, &agent);
    }
    let scratch = new_scratch(root)?;
    let outcome = (|| {
        let guard = batch_import::hold_directories(root, &scratch)?;
        let scratch_server = scratch.join("server.jar");
        progress(CreationPhase::DownloadingCore);
        let report_core = |received, total: Option<u64>| if let Some(total) = total {
            progress(CreationPhase::CoreBytes { received, total })
        };
        complete_download(
            download_command(url, &agent, &scratch_server)?,
            &scratch_server,
            &profile.sha256,
            Some((size, &report_core as &dyn Fn(u64, Option<u64>))),
        )?;
        finish_scratch(root, &scratch, guard, profile, &agent, progress)
    })();
    if outcome.is_err() {
        discard_scratch(&scratch);
    }
    outcome
}

/// Purpur (#144): the confirmed build must still be a successful official build
/// with the previewed MD5. The core is downloaded from its official URL and must
/// match that MD5; its SHA-256 then names the download directory. The folder also
/// records the MD5, so a later creation of the same build uses it without
/// downloading again, after checking the core's SHA-256 and MD5.
pub(super) fn prepare_purpur(
    root: &Path,
    profile: &CoreProfile,
    md5: &str,
    progress: &dyn Fn(CreationPhase),
) -> Result<(CoreProfile, Prepared)> {
    let agent = configured_paper_user_agent()?;
    let id = profile.build.parse::<u64>().map_err(|_| "CreationPreviewChanged")?;
    let builds = purpur_creation_builds(&profile.minecraft, &agent)?;
    if profile.family != "PURPUR" || !builds.iter().any(|build| build.id == id && build.md5 == md5) {
        return Err("CreationPreviewChanged".into());
    }
    if let Some(hash) = stored_purpur(root, md5)? {
        let profile = CoreProfile { sha256: hash, ..profile.clone() };
        let _lock = command_lock(root, &format!("download-{}.lock", profile.sha256), false)?;
        let directory = download_directory(root, &profile)?;
        // A cache cleanup may have removed the folder since the scan; then it is downloaded again.
        if directory.exists() {
            let prepared = reuse(root, &directory, &profile, &agent)?;
            if content_revision::file_md5(&prepared.0)? != md5 {
                return Err("CoreDownloadCacheInvalid".into());
            }
            return Ok((profile, prepared));
        }
    }
    let url = purpur_url(&profile.minecraft, id);
    let scratch = new_scratch(root)?;
    let mut published = false;
    let outcome = (|| {
        let guard = batch_import::hold_directories(root, &scratch)?;
        let scratch_server = scratch.join("server.jar");
        progress(CreationPhase::DownloadingCore);
        // The API states no size; the response's `Content-Length` sizes the bar
        // when it is trusted, else the dialog keeps an indeterminate bar (#157).
        let report_core = |received, total: Option<u64>| if let Some(total) = total {
            progress(CreationPhase::CoreBytes { received, total })
        };
        complete_download(
            download_command(&url, &agent, &scratch_server)?,
            &scratch_server,
            md5,
            Some((None, &report_core as &dyn Fn(u64, Option<u64>))),
        )?;
        let profile = CoreProfile { sha256: content_revision::file_revision(&scratch_server)?, ..profile.clone() };
        let _lock = command_lock(root, &format!("download-{}.lock", profile.sha256), false)?;
        let directory = download_directory(root, &profile)?;
        if directory.exists() {
            drop(guard);
            return Ok((profile.clone(), reuse(root, &directory, &profile, &agent)?));
        }
        // Names the folder by this MD5 too, so the next creation finds it before downloading.
        fs::write(scratch.join(PURPUR_MD5_FILE), md5).map_err(fail)?;
        let prepared = finish_scratch(root, &scratch, guard, &profile, &agent, progress)?;
        published = true;
        Ok((profile, prepared))
    })();
    if !published {
        discard_scratch(&scratch);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: &str = "33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c";
    const SHA256: &str = "d052f14d7a173734fba553711e5b570162e2f2a313267ee31a21b975a679be64";

    // #144: a Purpur download folder is found again by the official MD5 it records.
    #[test]
    fn a_purpur_download_folder_is_found_by_its_recorded_md5() {
        let raw = std::env::temp_dir().join(format!("ih-purpur-store-{}-{}", std::process::id(), clock()));
        fs::create_dir_all(raw.join("staging")).unwrap();
        let root = safe_directory(&raw).unwrap();
        let staging = root.join("staging");
        let (md5, other) = ("a".repeat(32), "b".repeat(32));
        let named = staging.join(format!("download-{SHA256}"));
        fs::create_dir(&named).unwrap();
        assert_eq!(stored_purpur(&root, &md5).unwrap(), None);
        fs::write(named.join(PURPUR_MD5_FILE), &other).unwrap();
        // A folder name that is not a SHA-256 is never used, whatever it records.
        let foreign = staging.join("download-not-a-hash");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join(PURPUR_MD5_FILE), &md5).unwrap();
        assert_eq!(stored_purpur(&root, &md5).unwrap(), None);
        assert_eq!(stored_purpur(&root, &other).unwrap().as_deref(), Some(SHA256));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn embedded_context_uses_only_official_mojang_objects_for_the_exact_version() {
        let object = format!("https://piston-data.mojang.com/v1/objects/{SHA1}/server.jar");
        let modern = format!("{SHA256}\t{object}\tmojang_26.3.jar\n");
        let metadata = modern_context(modern.as_bytes(), "26.3").unwrap();
        assert_eq!(metadata.object, SHA1);
        assert_eq!(metadata.sha256, SHA256);
        assert!(modern_context(modern.as_bytes(), "26.2").is_none());
        assert!(modern_context(
            modern
                .replace("piston-data.mojang.com", "example.com")
                .as_bytes(),
            "26.3"
        )
        .is_none());

        let legacy = format!("#Paperclip\nversion=1.16.5\noriginalHash={}\nsourceUrl=https\\://launcher.mojang.com/v1/objects/{SHA1}/server.jar\n", SHA256.to_uppercase());
        let metadata = legacy_context(legacy.as_bytes(), "1.16.5").unwrap();
        assert_eq!(metadata.object, SHA1);
        assert_eq!(metadata.sha256, SHA256);
        assert!(legacy_context(
            format!("{legacy}originalHash={SHA256}\n").as_bytes(),
            "1.16.5"
        )
        .is_none());
    }

    #[test]
    fn mojang_official_metadata_must_match_embedded_object_and_release() {
        let metadata_url = format!("{MOJANG_PACKAGES}{SHA1}/26.3.json");
        let manifest = json!({"versions": [{"id": "26.3", "type": "release", "sha1": SHA1, "url": metadata_url}]});
        assert_eq!(
            version_metadata_url(&manifest, "26.3").unwrap(),
            metadata_url
        );
        assert!(version_metadata_url(&manifest, "26.2").is_err());
        let url = format!("https://piston-data.mojang.com/v1/objects/{SHA1}/server.jar");
        let mut metadata = json!({"id": "26.3", "type": "release", "downloads": {"server": {"sha1": SHA1, "url": url}}});
        assert_eq!(mojang_server_download(&metadata, "26.3", SHA1).unwrap(), (url.as_str(), None));
        metadata["downloads"]["server"]["size"] = json!(32768);
        assert_eq!(mojang_server_download(&metadata, "26.3", SHA1).unwrap(), (url.as_str(), Some(32768)));
        metadata["type"] = json!("snapshot");
        assert!(mojang_server_download(&metadata, "26.3", SHA1).is_err());
    }
}
