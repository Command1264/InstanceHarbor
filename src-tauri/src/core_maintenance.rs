//! Explicit, stopped-instance JAR replacement with recoverable evidence.
use super::*;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
};
use std::path::{Component, Prefix};

const STORE: &str = ".instanceharbor-core-maintenance";
const PENDING: &str = "pending.json";
const REPARSE_POINT: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const MAX_JAR_BYTES: u64 = 512 * 1024 * 1024;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
    fn GetDriveTypeW(root: *const u16) -> u32;
}

/// The step a core update or restore is in, reported to the GUI (#60).
/// `Downloading` carries the official size when the source states one, else a
/// trusted `Content-Length` of the response (#157).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum CoreUpdatePhase {
    Checking,
    Downloading { received: u64, total: Option<u64> },
    /// The candidate with this SHA-256 was already downloaded, for example by
    /// an earlier item of the same batch or by the prefetch setting.
    Reusing,
    Verifying,
    BackingUp,
    Replacing,
}

/// A progress sink that ignores every update.
pub(super) fn no_progress(_: CoreUpdatePhase) {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind",
    deny_unknown_fields
)]
enum Action {
    Install {
        candidate_sha256: String,
        /// A Velocity update to another Velocity version, confirmed twice (#41).
        #[serde(default, skip_serializing_if = "is_false")]
        cross_version: bool,
    },
    Restore { backup_id: String },
}

/// Velocity files backed up and restored with a cross-version change (#41).
/// The `plugins` folder is not: the confirmation says so.
const PROXY_FILES: [&str; 2] = ["velocity.toml", "forwarding.secret"];
const PROXY_BACKUP: &str = "proxy-files";

/// Whether a change moves a Velocity proxy to another Velocity version.
fn crosses_versions(before: &CoreProfile, after: &CoreProfile) -> bool {
    before.family == "VELOCITY" && after.family == "VELOCITY" && before.minecraft != after.minecraft
}

/// Copies the proxy files that exist in `from` into the new folder `to`.
fn backup_proxy_files(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to).map_err(|error| file_error("create-proxy-backup", to, error))?;
    for name in PROXY_FILES {
        let source = from.join(name);
        if checked_entry(&source, false)? {
            let copy = to.join(name);
            fs::copy(&source, &copy).map_err(|error| file_error("backup-proxy-file", &copy, error))?;
            OpenOptions::new().write(true).open(&copy).and_then(|file| file.sync_all()).map_err(fail)?;
        }
    }
    Ok(())
}

/// Puts the proxy files of a backup folder back into the proxy folder.
fn restore_proxy_files(backup: &Path, directory: &Path) -> Result<()> {
    existing(backup, true)?;
    for name in PROXY_FILES {
        let saved = backup.join(name);
        if !checked_entry(&saved, false)? {
            continue;
        }
        let destination = directory.join(name);
        let temporary = directory.join(format!("{name}.{}.{}.tmp", std::process::id(), clock()));
        fs::copy(&saved, &temporary).map_err(|error| file_error("restore-proxy-file", &temporary, error))?;
        OpenOptions::new().write(true).open(&temporary).and_then(|file| file.sync_all()).map_err(fail)?;
        move_durable(&temporary, &destination, checked_entry(&destination, false)?)?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Intent {
    request: String,
    action: Action,
    name: String,
    directory: PathBuf,
    port: u16,
    registration_revision: String,
    intended_record_revision: String,
    before: CoreProfile,
    after: CoreProfile,
    created_at: u64,
    /// The core file name before and after this request (#112). Requests
    /// recorded before #112 have neither: their file name did not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after_file: Option<String>,
}

impl Intent {
    /// The core file names of this request; a request without them kept the
    /// name that `target` records.
    fn files<'a>(&'a self, target: &'a Target) -> (&'a str, &'a str) {
        let recorded = core_artifact::recorded(&target.config);
        let before = self.before_file.as_deref().unwrap_or(recorded);
        (before, self.after_file.as_deref().unwrap_or(before))
    }
}

/// Families whose official downloads are named `<family>-<version>-<build>.jar` (#112).
const OFFICIAL_NAMES: [&str; 4] = ["paper", "folia", "velocity", "purpur"];

/// The official download name of a core, for example `velocity-4.3.1-SNAPSHOT-52.jar`.
fn official_name(profile: &CoreProfile) -> Option<String> {
    let family = profile.family.to_ascii_lowercase();
    (OFFICIAL_NAMES.contains(&family.as_str()) && profile.build.parse::<u64>().is_ok())
        .then(|| format!("{family}-{}-{}.jar", profile.minecraft, profile.build))
        .filter(|name| official_form(name, &profile.family) && core_artifact::valid_name(name))
}

/// Whether `name` has exactly the official form `<family>-<version>-<build>.jar`
/// of `family`: the lowercase family, a version that starts with a digit, and
/// a numeric build.
fn official_form(name: &str, family: &str) -> bool {
    let family = family.to_ascii_lowercase();
    if !OFFICIAL_NAMES.contains(&family.as_str()) {
        return false;
    }
    let Some(rest) = name.strip_prefix(&format!("{family}-")).and_then(|rest| rest.strip_suffix(".jar")) else {
        return false;
    };
    let Some((version, build)) = rest.rsplit_once('-') else {
        return false;
    };
    version.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && version.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
        && !build.is_empty()
        && build.bytes().all(|byte| byte.is_ascii_digit())
}

/// The new core file name of an update from `before` to `after` (#112). Only a
/// name of the official form follows the update; `server.jar` and any other
/// name stay as they are.
pub(super) fn renamed_file(current: &str, before: &CoreProfile, after: &CoreProfile) -> Option<String> {
    if before.family != after.family || !official_form(current, &before.family) {
        return None;
    }
    official_name(after).filter(|name| name != current)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    Applied,
    NotApplied,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Completed {
    intent: Intent,
    outcome: Outcome,
}

#[derive(Deserialize)]
struct RunRelease {
    run: Run,
    exit: i32,
}

fn checked_entry(path: &Path, directory: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_attributes() & REPARSE_POINT != 0
                || !(if directory {
                    metadata.is_dir()
                } else {
                    metadata.is_file()
                })
            {
                return Err("CoreMaintenanceUnsafePath".into());
            }
            no_redirect(path)?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(file_error("inspect-core-maintenance", path, error)),
    }
}

fn existing(path: &Path, directory: bool) -> Result<()> {
    if checked_entry(path, directory)? {
        Ok(())
    } else {
        Err("CoreMaintenanceFileMissing".into())
    }
}

fn hold_directory(path: &Path) -> Result<File> {
    existing(path, true)?;
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|error| file_error("pin-core-directory", path, error))?;
    if handle.metadata().map_err(fail)?.file_attributes() & REPARSE_POINT != 0 {
        return Err("CoreMaintenanceUnsafePath".into());
    }
    Ok(handle)
}

pub(super) fn read_optional<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !checked_entry(path, false)? {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| file_error("open-core-metadata", path, error))?
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| file_error("read-core-metadata", path, error))?;
    if bytes.len() > 64 * 1024 {
        return Err("CoreMaintenanceMetadataTooLarge".into());
    }
    serde_json::from_slice(&bytes).map(Some).map_err(fail)
}

pub(super) fn move_durable(source: &Path, destination: &Path, replace: bool) -> Result<()> {
    move_durable_with_stage(source, destination, replace, "publish-core-file")
}

pub(super) fn move_durable_with_stage(source: &Path, destination: &Path, replace: bool, stage: &str) -> Result<()> {
    let from: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    // WRITE_THROUGH and, only for an already-verified destination, REPLACE_EXISTING.
    let flags = 0x8 | u32::from(replace);
    // Replacing fails while any handle to the destination is open, even a
    // short read-only one: the list hashing a core it cannot identify offline,
    // or a virus scanner. Wait for such readers, for at most 5 seconds.
    let mut attempts = 0;
    while unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        let error = io::Error::last_os_error();
        // A shared core is read-only for every one of its names (#62).
        if replace && error.raw_os_error() == Some(5) && shared_core::read_only(destination) {
            return shared_core::replace_read_only(source, destination);
        }
        attempts += 1;
        // ERROR_ACCESS_DENIED and ERROR_SHARING_VIOLATION.
        if !replace || !matches!(error.raw_os_error(), Some(5 | 32)) || attempts >= 50 {
            return Err(file_error(stage, destination, error));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub(super) fn write_durable(path: &Path, value: &impl Serialize, replace: bool) -> Result<()> {
    if checked_entry(path, false)? != replace {
        return Err("CoreMaintenanceDestinationChanged".into());
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(fail)?;
    let temporary = path.with_extension(format!("{}.{}.tmp", std::process::id(), clock()));
    let mut output = File::create_new(&temporary)
        .map_err(|error| file_error("create-core-metadata", &temporary, error))?;
    output.write_all(&bytes).map_err(fail)?;
    output.sync_all().map_err(fail)?;
    drop(output);
    move_durable(&temporary, path, replace)
}

pub(super) fn copy_verified(source: &Path, destination: &Path, sha256: &str) -> Result<()> {
    existing(source, false)?;
    let mut input = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(source)
        .map_err(|error| file_error("open-core-source", source, error))?;
    let metadata = input.metadata().map_err(fail)?;
    if metadata.file_attributes() & REPARSE_POINT != 0 || !metadata.is_file() {
        return Err("CoreMaintenanceUnsafePath".into());
    }
    if metadata.len() > MAX_JAR_BYTES {
        return Err("CoreArtifactTooLarge".into());
    }
    let mut output = File::create_new(destination)
        .map_err(|error| file_error("create-core-copy", destination, error))?;
    let copied = io::copy(&mut (&mut input).take(MAX_JAR_BYTES + 1), &mut output)
        .map_err(|error| file_error("copy-core-file", destination, error))?;
    if copied != metadata.len() {
        return Err("CoreArtifactChanged".into());
    }
    output.sync_all().map_err(fail)?;
    drop(output);
    require_hash(destination, sha256)
}

fn hash(path: &Path) -> Result<String> {
    existing(path, false)?;
    content_revision::file_revision(path)
}

fn require_hash(path: &Path, expected: &str) -> Result<()> {
    if hash(path)? == expected {
        Ok(())
    } else {
        Err("CoreArtifactHashMismatch".into())
    }
}

fn candidate_path(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err("CoreCandidatePathMustBeAbsolute".into());
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err("CoreCandidateMustBeLocal".into());
    };
    let drive = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
        _ => return Err("CoreCandidateMustBeLocal".into()),
    };
    let drive_root = [u16::from(drive), 58, 92, 0];
    if !matches!(unsafe { GetDriveTypeW(drive_root.as_ptr()) }, 2 | 3 | 5 | 6) {
        return Err("CoreCandidateMustBeLocal".into());
    }
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        match component {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::ParentDir => return Err("CoreMaintenanceUnsafePath".into()),
            _ => {}
        }
        if fs::symlink_metadata(&prefix)
            .map_err(fail)?
            .file_attributes()
            & REPARSE_POINT
            != 0
        {
            return Err("CoreMaintenanceUnsafePath".into());
        }
    }
    let resolved = path.canonicalize().map_err(fail)?;
    existing(&resolved, false)?;
    Ok(resolved)
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn trusted_profile(config: &Instance, sha256: String) -> Option<CoreProfile> {
    pinned_core_profile(sha256.clone()).or_else(|| {
        config
            .core_profile
            .as_ref()
            .filter(|profile| profile.sha256 == sha256 && !profile.unverified)
            .cloned()
    })
}

/// The family and Minecraft version of this exact core file for everything
/// except core updates (#166): the built-in list, the registered profile of
/// this file even when it was accepted unverified, or else what the JAR states
/// about itself. A registered profile of another file means the core changed,
/// which callers report as `CoreIdentityChanged`.
pub(super) fn known_profile(config: &Instance, jar: &Path, sha256: String) -> Option<CoreProfile> {
    if let Some(profile) = trusted_profile(config, sha256.clone()) {
        return Some(profile);
    }
    match config.core_profile.as_ref() {
        Some(saved) if saved.sha256 == sha256 => Some(saved.clone()),
        Some(_) => None,
        None => core_artifact::claim(jar).map(|claim| CoreProfile {
            family: claim.family,
            minecraft: claim.minecraft,
            build: String::new(),
            sha256,
            unverified: true,
            java: claim.java,
        }),
    }
}

/// A Purpur core that may be updated although it is not verified (#41): the
/// registered Purpur profile of this exact JAR, or else what the JAR states
/// about itself. Its build is confirmed by the official MD5 before an update.
pub(super) fn purpur_identity(config: &Instance, jar: &Path, sha256: &str) -> Option<CoreProfile> {
    if let Some(profile) = config.core_profile.as_ref().filter(|profile| profile.sha256 == sha256) {
        return (profile.family == "PURPUR").then(|| profile.clone());
    }
    let claim = core_artifact::claim(jar).filter(|claim| claim.family == "PURPUR")?;
    Some(CoreProfile {
        family: claim.family,
        minecraft: claim.minecraft,
        build: String::new(),
        sha256: sha256.to_owned(),
        unverified: true,
        java: claim.java,
    })
}

fn verify_pair(before: &CoreProfile, after: &CoreProfile, action: &Action) -> Result<()> {
    // Another version is allowed only for Velocity: an install confirmed as
    // cross-version, or the restore of a recorded backup (#41).
    let cross = crosses_versions(before, after);
    let cross_allowed = match action {
        Action::Install { cross_version, .. } => *cross_version,
        Action::Restore { .. } => true,
    };
    if !valid_hash(&before.sha256)
        || !valid_hash(&after.sha256)
        || before.family != after.family
        || (before.minecraft != after.minecraft && !(cross && cross_allowed))
        || before.sha256 == after.sha256
        || (!cross && before.build == after.build)
        || matches!(action, Action::Install { cross_version: true, .. } if !cross)
    {
        return Err("CoreCandidateIncompatible".into());
    }
    if let Action::Install { candidate_sha256, .. } = action {
        if candidate_sha256 != &after.sha256 {
            return Err("CoreArtifactHashMismatch".into());
        }
        if let (false, Ok(current), Ok(candidate)) =
            (cross, before.build.parse::<u64>(), after.build.parse::<u64>())
        {
            if candidate <= current {
                return Err("CoreCandidateIsNotNewer".into());
            }
        }
    }
    Ok(())
}

struct Target {
    config: Instance,
    directory: PathBuf,
}

impl Target {
    fn resolve(root: &Path, name: &str) -> Result<Self> {
        if !instance_name(name) || !admitted(root, name)? {
            return Err("InstanceExcludedOrInvalid".into());
        }
        let config = instance(root, name)?;
        if config.removed {
            return Err("InstanceRemovedFromManagement".into());
        }
        let directory = managed_directory(root, name, config.directory.as_deref())?;
        Ok(Self { config, directory })
    }

    fn store(&self) -> PathBuf {
        self.directory.join(STORE)
    }

    fn jar(&self) -> PathBuf {
        core_artifact::jar(&self.directory, &self.config)
    }

    fn pending(&self) -> Result<Option<Intent>> {
        read_pending(&self.directory)
    }

    fn stopped(&self, root: &Path) -> Result<()> {
        // A Velocity proxy states its port in velocity.toml, not server.properties (#41).
        let configured = if registered_velocity(&self.config).is_some() {
            velocity_binding(&self.directory)?.0 .1
        } else {
            property_port(&self.directory)?
        };
        if configured != self.config.port {
            return Err("PortChanged".into());
        }
        port_unassigned(root, self.config.port, &self.config.name)?;
        let observed = status(root, &self.config)?;
        if observed["state"] != "Stopped" {
            return Err("InstanceNotConfirmedStopped".into());
        }
        instance_port_free(&self.config)?;
        if observed["run"].is_null() {
            return self
                .config
                .core_local_create
                .then_some(())
                .ok_or_else(|| "CoreStopEvidenceMissing".to_owned());
        }
        let run: Run = serde_json::from_value(observed["run"].clone()).map_err(fail)?;
        let folder = root.join("runs").join(&self.config.name);
        let release: RunRelease =
            read_optional(&folder.join("run-release.json"))?.ok_or("CoreStopEvidenceMissing")?;
        let exit: Option<Option<i32>> = read_optional(&folder.join("exit.json"))?;
        if release.run != run || release.exit != 0 || exit != Some(Some(0)) {
            return Err("CoreStopEvidenceUnconfirmed".into());
        }
        Ok(())
    }

    fn validate_intent(&self, intent: &Intent, request: &str) -> Result<()> {
        if intent.request != request
            || !token(request)
            || intent.name != self.config.name
            || intent.directory != self.directory
            || intent.port == 0
            || !valid_hash(&intent.registration_revision)
            || !valid_hash(&intent.intended_record_revision)
            || matches!(&intent.action, Action::Restore { backup_id } if !token(backup_id))
            || [&intent.before_file, &intent.after_file]
                .iter()
                .any(|file| file.as_deref().is_some_and(|file| !core_artifact::valid_name(file)))
        {
            return Err("CoreMaintenanceIdentityChanged".into());
        }
        verify_pair(&intent.before, &intent.after, &intent.action)
    }

    fn bind(&self, intent: &Intent, request: &str) -> Result<()> {
        self.validate_intent(intent, request)?;
        if intent.port != self.config.port {
            return Err("CoreMaintenanceIdentityChanged".into());
        }
        Ok(())
    }
}

fn read_pending(directory: &Path) -> Result<Option<Intent>> {
    let store = directory.join(STORE);
    if !checked_entry(&store, true)? {
        return Ok(None);
    }
    read_optional(&store.join(PENDING))
}

pub(super) fn assert_start_allowed(directory: &Path) -> Result<()> {
    if read_pending(directory)?.is_some() {
        return Err(
            "CoreMaintenancePending: reconcile the recorded request before starting".into(),
        );
    }
    Ok(())
}

fn completed(target: &Target, request: &str) -> Result<Option<Completed>> {
    let folder = target.store().join(request);
    if !checked_entry(&folder, true)? {
        return Ok(None);
    }
    let result: Option<Completed> = read_optional(&folder.join("result.json"))?;
    if let Some(result) = &result {
        target.validate_intent(&result.intent, request)?;
    }
    Ok(result)
}

fn report(result: &Completed, replayed: bool) -> Value {
    let id = &result.intent.request;
    json!({"workId": id, "request": id, "outcome": result.outcome,
        "installed": if result.outcome == Outcome::Applied { &result.intent.after } else { &result.intent.before },
        "backupId": (result.outcome == Outcome::Applied).then_some(id), "replayed": replayed})
}

pub(super) fn activity(root: &Path, name: &str) -> Result<Vec<Value>> {
    let target = Target::resolve(root, name)?;
    let store = target.store();
    if !checked_entry(&store, true)? {
        return Ok(Vec::new());
    }
    let pending = target.pending()?;
    let mut rows = Vec::new();
    if let Some(intent) = &pending {
        target.bind(intent, &intent.request)?;
        rows.push(
            json!({"id":intent.request,"action":format!("core-{}",kind(&intent.action)),
            "instance":name,"state":"Unconfirmed","createdAt":intent.created_at}),
        );
    }
    for entry in fs::read_dir(&store).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let filename = entry.file_name();
        let Some(id) = filename.to_str().filter(|id| token(id)) else {
            continue;
        };
        if pending.as_ref().is_some_and(|intent| intent.request == id) {
            continue;
        }
        if let Some(result) = completed(&target, id)? {
            rows.push(json!({"id":id,"action":format!("core-{}",kind(&result.intent.action)),"instance":name,
                "state":if result.outcome == Outcome::Applied {"Completed"} else {"Failed"},
                "createdAt":result.intent.created_at}));
        }
    }
    Ok(rows)
}

fn state(root: &Path, name: &str) -> Result<Value> {
    let target = Target::resolve(root, name)?;
    let pending = target.pending()?;
    if let Some(pending) = &pending {
        target.bind(pending, &pending.request)?;
    }
    let current = hash(&target.jar());
    let installed = current
        .as_ref()
        .ok()
        .and_then(|sha| trusted_profile(&target.config, sha.clone()))
        .or_else(|| {
            pending.as_ref().and_then(|pending| {
                let sha = current.as_ref().ok()?;
                (sha == &pending.after.sha256).then(|| pending.after.clone())
            })
        });
    // An unverified Purpur may still be updated: the source check confirms its
    // build by the official MD5, and the update registers it as verified (#41).
    let purpur = installed.is_none().then(|| {
        current.as_ref().ok().and_then(|sha| purpur_identity(&target.config, &target.jar(), sha))
    }).flatten();
    let reason = if pending.is_some() {
        Some("CoreMaintenancePending".to_owned())
    } else if installed.is_none() && purpur.is_none() {
        Some(
            current
                .as_ref()
                .err()
                .cloned()
                .unwrap_or_else(|| "CoreProfileUnverified".to_owned()),
        )
    } else {
        target.stopped(root).err()
    };
    let mut backups = Vec::new();
    let store = target.store();
    if checked_entry(&store, true)? {
        for entry in fs::read_dir(&store).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let filename = entry.file_name();
            let Some(id) = filename.to_str().filter(|name| token(name)) else {
                continue;
            };
            if pending.as_ref().is_some_and(|intent| intent.request == id) {
                continue;
            }
            if let Some(result) = completed(&target, id)? {
                if result.outcome == Outcome::Applied
                    && installed.as_ref().is_some_and(|profile| {
                        profile.sha256 != result.intent.before.sha256
                            && profile.family == result.intent.before.family
                            && (profile.minecraft == result.intent.before.minecraft
                                || crosses_versions(profile, &result.intent.before))
                    })
                {
                    backups.push((
                        result.intent.created_at,
                        id.to_owned(),
                        result.intent.before,
                        result.intent.before_file,
                    ));
                }
            }
        }
    }
    backups.sort_by(|left, right| (right.0, &right.1).cmp(&(left.0, &left.1)));
    let core_file = core_artifact::recorded(&target.config);
    let backups: Vec<Value> = backups.into_iter().map(|(created_at, id, profile, file)| {
        // A restore to another Velocity version also restores its proxy files.
        let cross = installed.as_ref().is_some_and(|current| crosses_versions(current, &profile));
        // A restore puts back the file name of the backup (#112).
        let file = file.filter(|file| file != core_file);
        json!({"createdAt": created_at, "id": id, "profile": profile, "crossVersion": cross, "renameTo": file})
    }).collect();
    let pending = pending.map(|intent| {
        json!({"request":intent.request, "kind":kind(&intent.action), "action":intent.action,
        "before":intent.before, "after":intent.after})
    });
    let prepared = current.as_ref().ok().and_then(|hash| {
        core_prefetch::status(root, name, hash).ok().flatten()
    });
    // What an unverified JAR states about itself, shown as an offline reading
    // (#48). It does not make the core writable: `reason` still applies.
    let identified = installed
        .is_none()
        .then(|| core_identity::read_identity(&target.jar()).ok().flatten())
        .flatten()
        .map(|identity| {
            json!({"family":identity.family,"minecraft":identity.minecraft_version,"build":identity.build})
        })
        .or_else(|| purpur.as_ref().map(|profile| json!({"family":profile.family,"minecraft":profile.minecraft,"build":null})));
    Ok(
        json!({"name":name,"installed":installed,"identified":identified,"currentSha256":current.ok(),"pending":pending,
        "backups":backups,"canWrite":reason.is_none(),"reason":reason,"prepared":prepared,"coreFile":core_file}),
    )
}

pub(super) fn require_stopped(root: &Path, name: &str) -> Result<()> {
    let target = Target::resolve(root, name)?;
    assert_start_allowed(&target.directory)?;
    target.stopped(root)
}

fn kind(action: &Action) -> &'static str {
    match action {
        Action::Install { .. } => "install",
        Action::Restore { .. } => "restore",
    }
}

fn compute_outcome(installed: &str, intent: &Intent) -> Result<Outcome> {
    if installed == intent.before.sha256 {
        Ok(Outcome::NotApplied)
    } else if installed == intent.after.sha256 {
        Ok(Outcome::Applied)
    } else {
        Err(
            "CoreMaintenanceResultUnconfirmed: the installed JAR differs from both recorded hashes"
                .into(),
        )
    }
}

fn config_revision(config: &Instance) -> Result<String> {
    content_revision::revision(&serde_json::to_vec(config).map_err(fail)?)
}

fn update_config(root: &Path, target: &Target, intent: &Intent, outcome: Outcome) -> Result<()> {
    let config = instance(root, &target.config.name)?;
    let revision = registration_revision(root, &target.config.name)?;
    if outcome == Outcome::Applied && config_revision(&config)? == intent.intended_record_revision {
        return Ok(());
    }
    if revision != intent.registration_revision {
        return Err("CoreMaintenanceRegistrationChanged".into());
    }
    if outcome == Outcome::Applied {
        let mut next = config;
        next.core_profile = Some(intent.after.clone());
        if let Some(file) = &intent.after_file {
            next.core_file = core_artifact::stored(file);
        }
        if config_revision(&next)? != intent.intended_record_revision {
            return Err("CoreMaintenanceRegistrationChanged".into());
        }
        write_durable(&record_path(root, &target.config.name), &next, true)?;
    }
    Ok(())
}

/// Removes the core file that a renamed update replaced, while it still holds
/// the backed-up bytes (#112). Another file under that name is left alone.
fn remove_replaced(path: &Path, sha256: &str) -> Result<()> {
    if checked_entry(path, false)? && hash(path)? == sha256 {
        fs::remove_file(path).map_err(|error| file_error("remove-replaced-core", path, error))?;
    }
    Ok(())
}

/// The core file that a request installed or left: the new name once it
/// exists, otherwise the old one (#112).
fn installed_core(target: &Target, intent: &Intent) -> PathBuf {
    let (old, new) = intent.files(target);
    let renamed = target.directory.join(new);
    if old != new && checked_entry(&renamed, false).unwrap_or(false) {
        renamed
    } else {
        target.directory.join(old)
    }
}

fn finish(root: &Path, target: &Target, intent: Intent, replayed: bool) -> Result<Value> {
    target.bind(&intent, &intent.request)?;
    let store = target.store();
    let folder = store.join(&intent.request);
    let _folder = hold_directory(&folder)?;
    let installed = hash(&installed_core(target, &intent))?;
    let outcome = compute_outcome(&installed, &intent)?;
    if outcome == Outcome::Applied {
        require_hash(&folder.join("before.jar"), &intent.before.sha256)?;
        let (old, new) = intent.files(target);
        if old != new {
            remove_replaced(&target.directory.join(old), &intent.before.sha256)?;
        }
    }
    update_config(root, target, &intent, outcome)?;
    let result_path = folder.join("result.json");
    let result = Completed { intent, outcome };
    if let Some(saved) = completed(target, &result.intent.request)? {
        let expected = serde_json::to_vec(&result).map_err(fail)?;
        if serde_json::to_vec(&saved).map_err(fail)? != expected {
            return Err("CoreMaintenanceRecordedOutcomeChanged".into());
        }
    } else {
        write_durable(&result_path, &result, false)?;
    }
    if result.outcome == Outcome::NotApplied {
        // A restore may have put back proxy files before the JAR stayed: undo it.
        let proxy = folder.join(PROXY_BACKUP);
        if checked_entry(&proxy, true)? {
            restore_proxy_files(&proxy, &target.directory)?;
            for name in PROXY_FILES {
                let saved = proxy.join(name);
                if checked_entry(&saved, false)? {
                    fs::remove_file(&saved).map_err(|error| file_error("discard-unapplied-core", &saved, error))?;
                }
            }
            fs::remove_dir(&proxy).map_err(|error| file_error("discard-unapplied-core", &proxy, error))?;
        }
        for name in ["next.jar", "before.jar"] {
            let unused = folder.join(name);
            if checked_entry(&unused, false)? {
                fs::remove_file(&unused)
                    .map_err(|error| file_error("discard-unapplied-core", &unused, error))?;
            }
        }
    }
    // Publish the completed receipt before removing the start guard. A lost
    // acknowledgement can be reconciled or replayed with the original ID.
    let pending = store.join(PENDING);
    let settled = folder.join("settled.json");
    if !checked_entry(&pending, false)? || checked_entry(&settled, false)? {
        return Err("CoreMaintenanceJournalChanged".into());
    }
    move_durable(&pending, &settled, false)?;
    Ok(report(&result, replayed))
}

#[allow(clippy::too_many_arguments)]
fn run_action(
    root: &Path,
    target: Target,
    request: &str,
    expected_current_sha256: &str,
    action: Action,
    candidate: Option<(&Path, &CoreProfile)>,
    known_before: Option<&CoreProfile>,
    progress: &dyn Fn(CoreUpdatePhase),
    begin_commit: impl FnOnce() -> Result<()>,
) -> Result<Value> {
    if !token(request) || !valid_hash(expected_current_sha256) {
        return Err("InvalidCoreMaintenanceRequest".into());
    }
    agent_rebuild::assert_idle(root, &target.config.name)?;
    let _lease = claim_runtime_directory(&target.directory)?;
    let _directory = hold_directory(&target.directory)?;
    assert_start_allowed(&target.directory)?;
    if let Some(result) = completed(&target, request)? {
        if result.intent.action != action || result.intent.before.sha256 != expected_current_sha256
        {
            return Err("RequestConflict".into());
        }
        return Ok(report(&result, true));
    }
    target.stopped(root)?;
    scan_policy::verify_import_idle(&target.directory)?;
    let before_sha = hash(&target.jar())?;
    if before_sha != expected_current_sha256 {
        return Err("CoreCurrentChanged".into());
    }
    // `known_before` is an unverified Purpur whose build the source matched by
    // its official MD5; it must still be the registered core.
    let before = trusted_profile(&target.config, before_sha.clone())
        .or_else(|| {
            let registered = purpur_identity(&target.config, &target.jar(), &before_sha)?;
            known_before.filter(|known| {
                known.sha256 == before_sha && known.family == registered.family && known.minecraft == registered.minecraft
            }).cloned()
        })
        .ok_or("CoreProfileUnverified")?;
    let store = target.store();
    let before_file = core_artifact::recorded(&target.config).to_owned();
    let (source, after, after_file) = match (&action, candidate) {
        (Action::Install { .. }, Some((source, profile))) => {
            // An official download name follows the update; any other stays (#112).
            let renamed = renamed_file(&before_file, &before, profile);
            (candidate_path(source)?, profile.clone(), renamed.unwrap_or_else(|| before_file.clone()))
        }
        (Action::Restore { backup_id }, None) => {
            if !token(backup_id) || request == backup_id {
                return Err("InvalidCoreBackupId".into());
            }
            let backup = completed(&target, backup_id)?
                .filter(|saved| saved.outcome == Outcome::Applied)
                .ok_or("CoreBackupUnavailable")?;
            // A restore puts back the file name of the backup, when it recorded one.
            let file = backup.intent.before_file.clone().unwrap_or_else(|| before_file.clone());
            (store.join(backup_id).join("before.jar"), backup.intent.before, file)
        }
        _ => return Err("InvalidCoreMaintenanceRequest".into()),
    };
    verify_pair(&before, &after, &action)?;
    if !core_artifact::valid_name(&after_file) {
        return Err("CoreMaintenanceUnsafePath".into());
    }
    if after_file != before_file && checked_entry(&target.directory.join(&after_file), false)? {
        return Err("CoreFileNameTaken".into());
    }
    progress(CoreUpdatePhase::Verifying);
    require_hash(&source, &after.sha256)?;
    begin_commit()?;
    if !checked_entry(&store, true)? {
        fs::create_dir(&store)
            .map_err(|error| file_error("create-core-backup-store", &store, error))?;
    }
    let _store = hold_directory(&store)?;
    let folder = store.join(request);
    // A crash just before publishing the first intent can leave an empty
    // directory. It is safe to reuse only if no preparation has started.
    if !checked_entry(&folder, true)? {
        fs::create_dir(&folder)
            .map_err(|error| file_error("create-core-request", &folder, error))?;
    }
    let _folder = hold_directory(&folder)?;
    if fs::read_dir(&folder).map_err(fail)?.next().is_some() {
        return Err("CoreMaintenanceRequestDirectoryNotEmpty".into());
    }
    let original_registration_revision = registration_revision(root, &target.config.name)?;
    let mut next = target.config.clone();
    next.core_profile = Some(after.clone());
    next.core_file = core_artifact::stored(&after_file);
    let intent = Intent {
        request: request.to_owned(),
        action,
        name: target.config.name.clone(),
        directory: target.directory.clone(),
        port: target.config.port,
        registration_revision: original_registration_revision,
        intended_record_revision: config_revision(&next)?,
        before,
        after,
        created_at: epoch_ms(),
        before_file: Some(before_file),
        after_file: Some(after_file),
    };
    write_durable(&store.join(PENDING), &intent, false)?;
    let prepare_and_replace = || -> Result<()> {
        let stage = folder.join("next.jar");
        // The new core is another name of the shared file when it can be (#62).
        shared_core::place(root, &source, &intent.after.sha256, &stage)?;
        progress(CoreUpdatePhase::BackingUp);
        copy_verified(
            &target.jar(),
            &folder.join("before.jar"),
            &intent.before.sha256,
        )?;
        if crosses_versions(&intent.before, &intent.after) {
            // The current proxy files are kept with this request; a restore
            // to the other version then puts back the files of its backup.
            backup_proxy_files(&target.directory, &folder.join(PROXY_BACKUP))?;
            target.stopped(root)?;
            if let Action::Restore { backup_id } = &intent.action {
                let saved = store.join(backup_id).join(PROXY_BACKUP);
                if checked_entry(&saved, true)? {
                    restore_proxy_files(&saved, &target.directory)?;
                }
            }
        }
        target.stopped(root)?;
        if registration_revision(root, &target.config.name)? != intent.registration_revision {
            return Err("CoreMaintenanceRegistrationChanged".into());
        }
        require_hash(&stage, &intent.after.sha256)?;
        require_hash(&target.jar(), &intent.before.sha256)?;
        progress(CoreUpdatePhase::Replacing);
        let (old, new) = intent.files(&target);
        if old == new {
            return move_durable(&stage, &target.jar(), true);
        }
        // Renamed (#112): publish the new name first, then remove the old one.
        // A crash in between leaves both; `finish` removes the old file.
        move_durable(&stage, &target.directory.join(new), false)?;
        remove_replaced(&target.directory.join(old), &intent.before.sha256)
    };
    prepare_and_replace()
        .map_err(|cause| format!("CoreMaintenancePending: reconcile request {request}: {cause}"))?;
    finish(root, &target, intent, false)
        .map_err(|cause| format!("CoreMaintenancePending: reconcile request {request}: {cause}"))
}

#[cfg(test)]
pub(super) fn install_verified(
    root: &Path,
    name: &str,
    request: &str,
    expected_current_sha256: &str,
    candidate_path: &Path,
    profile: &CoreProfile,
) -> Result<Value> {
    install_verified_guarded(root, name, request, expected_current_sha256, candidate_path, profile, &no_progress, || Ok(()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn install_verified_guarded(
    root: &Path,
    name: &str,
    request: &str,
    expected_current_sha256: &str,
    candidate_path: &Path,
    profile: &CoreProfile,
    progress: &dyn Fn(CoreUpdatePhase),
    begin_commit: impl FnOnce() -> Result<()>,
) -> Result<Value> {
    let target = Target::resolve(root, name)?;
    run_action(
        root,
        target,
        request,
        expected_current_sha256,
        Action::Install {
            candidate_sha256: profile.sha256.clone(),
            cross_version: false,
        },
        Some((candidate_path, profile)),
        None,
        progress,
        begin_commit,
    )
}

/// Moves a stopped Velocity proxy to `profile`, a build of another Velocity
/// version that the user confirmed twice (#41). velocity.toml and
/// forwarding.secret are backed up with the request and restored with it.
pub(super) fn install_cross_version(
    root: &Path,
    name: &str,
    request: &str,
    expected_current_sha256: &str,
    candidate_path: &Path,
    profile: &CoreProfile,
    progress: &dyn Fn(CoreUpdatePhase),
) -> Result<Value> {
    let target = Target::resolve(root, name)?;
    let action = Action::Install { candidate_sha256: profile.sha256.clone(), cross_version: true };
    run_action(root, target, request, expected_current_sha256, action,
        Some((candidate_path, profile)), None, progress, || Ok(()))
}

/// Installs `after` over an unverified Purpur whose build is `before` (#41).
#[allow(clippy::too_many_arguments)]
pub(super) fn install_identified(
    root: &Path,
    name: &str,
    request: &str,
    expected_current_sha256: &str,
    candidate_path: &Path,
    before: &CoreProfile,
    after: &CoreProfile,
    progress: &dyn Fn(CoreUpdatePhase),
    begin_commit: impl FnOnce() -> Result<()>,
) -> Result<Value> {
    let target = Target::resolve(root, name)?;
    let action = Action::Install { candidate_sha256: after.sha256.clone(), cross_version: false };
    run_action(root, target, request, expected_current_sha256, action,
        Some((candidate_path, after)), Some(before), progress, begin_commit)
}

fn install_pinned(
    root: &Path,
    name: &str,
    request: &str,
    current: &str,
    candidate: &str,
    expected: &str,
    progress: &dyn Fn(CoreUpdatePhase),
) -> Result<Value> {
    let profile = pinned_core_profile(expected.to_owned()).ok_or("CoreCandidateUnverified")?;
    install_verified_guarded(root, name, request, current, Path::new(candidate), &profile, progress, || Ok(()))
}

fn reconcile(root: &Path, name: &str, request: &str) -> Result<Value> {
    if !token(request) {
        return Err("InvalidCoreMaintenanceRequest".into());
    }
    let target = Target::resolve(root, name)?;
    let _lease = claim_runtime_directory(&target.directory)?;
    let _directory = hold_directory(&target.directory)?;
    let Some(intent) = target.pending()? else {
        let result = completed(&target, request)?.ok_or("CoreMaintenanceRequestNotFound")?;
        return Ok(report(&result, true));
    };
    target.bind(&intent, request)?;
    let _store = hold_directory(&target.store())?;
    target.stopped(root)?;
    scan_policy::verify_import_idle(&target.directory)?;
    finish(root, &target, intent, true)
}

pub(super) fn dispatch(root: &Path, verb: &str, args: &[String]) -> Option<Result<Value>> {
    dispatch_with_progress(root, verb, args, &no_progress)
}

pub(super) fn dispatch_with_progress(
    root: &Path,
    verb: &str,
    args: &[String],
    progress: &dyn Fn(CoreUpdatePhase),
) -> Option<Result<Value>> {
    Some(match (verb, args) {
        ("core-state", [name]) => state(root, name),
        ("core-install", [name, id, before, path, after]) => {
            install_pinned(root, name, id, before, path, after, progress)
        }
        ("core-restore", [name, id, before, backup]) => {
            Target::resolve(root, name).and_then(|target| {
                run_action(
                    root,
                    target,
                    id,
                    before,
                    Action::Restore {
                        backup_id: backup.clone(),
                    },
                    None,
                    None,
                    progress,
                    || Ok(()),
                )
            })
        }
        ("core-reconcile", [name, id]) => reconcile(root, name, id),
        ("core-state" | "core-install" | "core-restore" | "core-reconcile", _) => {
            Err("InvalidCoreMaintenanceArguments".into())
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    /// Tests run in parallel and may read the same clock value.
    static NEXT_FIXTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    impl Fixture {
        fn new() -> Self {
            let temporary = std::env::temp_dir().canonicalize().unwrap();
            let next = NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = temporary.join(format!("ih-core-test-{}-{}-{next}", std::process::id(), clock()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn workspace(&self) -> Target {
            for name in ["instances", "instances/server", "registry", "runs"] {
                fs::create_dir(self.0.join(name)).unwrap();
            }
            save(&self.0.join("scan-policy.json"), &json!({})).unwrap();
            let directory = self.0.join("instances").join("server");
            fs::write(directory.join("server.jar"), b"first").unwrap();
            fs::write(directory.join("other-data"), b"unmodified data").unwrap();
            let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
            fs::write(
                directory.join("server.properties"),
                format!("server-ip=127.0.0.1\nserver-port={port}\n"),
            )
            .unwrap();
            let config = Instance {
                core_file: None,
                name: "server".into(),
                java: self.0.join("unused-java.exe"),
                port,
                velocity_listen_address: None,
                removed: false,
                directory: None,
                jvm: None,
                timing: None,
                auto_restart: None,
                core_profile: Some(profile(b"first", "112")),
                core_local_create: true,
                management_discovered: false,
            };
            save(&record_path(&self.0, "server"), &config).unwrap();
            Target { config, directory }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn profile(bytes: &[u8], build: &str) -> CoreProfile {
        CoreProfile { unverified: false, java: None,
            family: "PAPER".into(),
            minecraft: "26.2".into(),
            build: build.into(),
            sha256: content_revision::revision(bytes).unwrap(),
        }
    }

    #[test]
    fn verifies_local_bytes_before_install_and_restores_explicit_backup() {
        let fixture = Fixture::new();
        let target = fixture.workspace();
        let candidate = fixture.0.join("pinned-test.jar");
        let before = profile(b"first", "112");
        let after = profile(b"second", "134");
        let install =
            |id| install_verified(&fixture.0, "server", id, &before.sha256, &candidate, &after);
        fs::write(&candidate, b"invalid download").unwrap();
        assert_eq!(install("bad").unwrap_err(), "CoreArtifactHashMismatch");
        assert!(!target.store().exists());
        fs::write(&candidate, b"second").unwrap();
        let result = install("update").unwrap();
        assert_eq!(result["outcome"], "applied");
        assert_eq!(fs::read(target.jar()).unwrap(), b"second");
        assert_eq!(
            state(&fixture.0, "server").unwrap()["installed"]["build"],
            "134"
        );
        fs::remove_file(&candidate).unwrap();
        assert_eq!(install("update").unwrap()["replayed"], true);
        let restore = run_action(
            &fixture.0,
            Target::resolve(&fixture.0, "server").unwrap(),
            "restore",
            &after.sha256,
            Action::Restore {
                backup_id: "update".into(),
            },
            None,
            None,
            &no_progress,
            || Ok(()),
        )
        .unwrap();
        assert_eq!(restore["outcome"], "applied");
        assert_eq!(fs::read(target.jar()).unwrap(), b"first");
        let history = activity(&fixture.0, "server").unwrap();
        assert_eq!(history.len(), 2);
        assert!(history.iter().any(|row| row["id"] == "update"
            && row["action"] == "core-install"
            && row["state"] == "Completed"));
        assert!(history.iter().any(|row| row["id"] == "restore"
            && row["action"] == "core-restore"
            && row["state"] == "Completed"));
        assert_eq!(
            fs::read(target.directory.join("other-data")).unwrap(),
            b"unmodified data"
        );
        assert!(assert_start_allowed(&target.directory).is_ok());
    }

    // #41: a Velocity proxy is checked against velocity.toml. #112: an official
    // file name follows a build update, and its restore puts the old name back.
    #[test]
    fn velocity_build_update_renames_an_official_name_and_restores_it() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        let directory = target.directory.clone();
        fs::remove_file(directory.join("server.properties")).unwrap();
        fs::rename(directory.join("server.jar"), directory.join("velocity-4.2.1-SNAPSHOT-38.jar")).unwrap();
        let velocity = |bytes: &[u8], build: &str| CoreProfile { family: "VELOCITY".into(), minecraft: "4.2.1-SNAPSHOT".into(), ..profile(bytes, build) };
        target.config.core_file = Some("velocity-4.2.1-SNAPSHOT-38.jar".into());
        target.config.core_profile = Some(velocity(b"first", "38"));
        save(&record_path(&fixture.0, "server"), &target.config).unwrap();
        assert!(state(&fixture.0, "server").unwrap()["reason"].as_str().is_some_and(|reason| reason != "PortChanged"),
            "a missing velocity.toml is not read as server.properties");
        fs::write(directory.join("velocity.toml"), format!("bind = \"127.0.0.1:{}\"\n", target.config.port)).unwrap();
        let candidate = fixture.0.join("velocity-4.2.1-SNAPSHOT-43.jar");
        fs::write(&candidate, b"second").unwrap();
        let (before, after) = (velocity(b"first", "38"), velocity(b"second", "43"));
        assert_eq!(state(&fixture.0, "server").unwrap()["canWrite"], true);
        install_verified(&fixture.0, "server", "proxy-update", &before.sha256, &candidate, &after).unwrap();
        assert_eq!(fs::read(directory.join("velocity-4.2.1-SNAPSHOT-43.jar")).unwrap(), b"second");
        assert!(!directory.join("velocity-4.2.1-SNAPSHOT-38.jar").exists(), "no old core file is left");
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file.as_deref(), Some("velocity-4.2.1-SNAPSHOT-43.jar"));
        let current = state(&fixture.0, "server").unwrap();
        assert_eq!((&current["installed"]["build"], &current["coreFile"]), (&json!("43"), &json!("velocity-4.2.1-SNAPSHOT-43.jar")));
        assert_eq!(current["backups"][0]["renameTo"], "velocity-4.2.1-SNAPSHOT-38.jar");
        let args = ["server".into(), "proxy-restore".into(), after.sha256.clone(), "proxy-update".into()];
        dispatch(&fixture.0, "core-restore", &args).unwrap().unwrap();
        assert_eq!(fs::read(directory.join("velocity-4.2.1-SNAPSHOT-38.jar")).unwrap(), b"first");
        assert!(!directory.join("velocity-4.2.1-SNAPSHOT-43.jar").exists());
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file.as_deref(), Some("velocity-4.2.1-SNAPSHOT-38.jar"));
        fs::write(directory.join("velocity.toml"), "bind = \"127.0.0.1:1\"\n").unwrap();
        assert_eq!(state(&fixture.0, "server").unwrap()["reason"], "PortChanged");
    }

    // #112: only a name of the exact official form follows an update.
    #[test]
    fn only_an_official_file_name_follows_the_update() {
        let core = |family: &str, version: &str, build: &str| CoreProfile { family: family.into(), minecraft: version.into(), ..profile(b"x", build) };
        let velocity = (core("VELOCITY", "4.2.1-SNAPSHOT", "38"), core("VELOCITY", "4.3.1-SNAPSHOT", "52"));
        assert_eq!(renamed_file("velocity-4.2.1-SNAPSHOT-38.jar", &velocity.0, &velocity.1).as_deref(), Some("velocity-4.3.1-SNAPSHOT-52.jar"));
        let paper = (core("PAPER", "26.2", "112"), core("PAPER", "26.2", "134"));
        assert_eq!(renamed_file("paper-26.2-112.jar", &paper.0, &paper.1).as_deref(), Some("paper-26.2-134.jar"));
        // A name that already states another build is still the official form.
        assert_eq!(renamed_file("paper-26.2-100.jar", &paper.0, &paper.1).as_deref(), Some("paper-26.2-134.jar"));
        let purpur = (core("PURPUR", "26.3", "2659"), core("PURPUR", "26.3", "2660"));
        assert_eq!(renamed_file("purpur-26.3-2659.jar", &purpur.0, &purpur.1).as_deref(), Some("purpur-26.3-2660.jar"));
        let folia = (core("FOLIA", "26.3", "1"), core("FOLIA", "26.3", "2"));
        assert_eq!(renamed_file("folia-26.3-1.jar", &folia.0, &folia.1).as_deref(), Some("folia-26.3-2.jar"));
        for kept in ["server.jar", "my-proxy.jar", "Paper-26.2-112.jar", "paper-26.2-112.JAR", "paper-26.2.jar",
            "paper-26.2-b112.jar", "paper--112.jar", "folia-26.2-112.jar", "paper-latest-112.jar"] {
            assert_eq!(renamed_file(kept, &paper.0, &paper.1), None, "{kept}");
        }
        let spigot = (core("SPIGOT", "1.8.8", "1"), core("SPIGOT", "1.8.8", "2"));
        assert_eq!(renamed_file("spigot-1.8.8-1.jar", &spigot.0, &spigot.1), None);
        assert_eq!(renamed_file("paper-26.2-112.jar", &paper.0, &paper.0), None, "the same build keeps its name");
    }

    // #112: server.jar is never renamed.
    #[test]
    fn server_jar_keeps_its_name_after_an_update() {
        let fixture = Fixture::new();
        let target = fixture.workspace();
        let candidate = fixture.0.join("paper-26.2-134.jar");
        fs::write(&candidate, b"second").unwrap();
        install_verified(&fixture.0, "server", "update", &profile(b"first", "112").sha256, &candidate, &profile(b"second", "134")).unwrap();
        assert_eq!(fs::read(target.directory.join("server.jar")).unwrap(), b"second");
        assert!(!target.directory.join("paper-26.2-134.jar").exists());
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file, None);
        assert_eq!(state(&fixture.0, "server").unwrap()["backups"][0]["renameTo"], Value::Null);
    }

    fn official_paper(fixture: &Fixture, name: &str) -> Target {
        let mut target = fixture.workspace();
        fs::rename(target.directory.join("server.jar"), target.directory.join(name)).unwrap();
        target.config.core_file = Some(name.into());
        save(&record_path(&fixture.0, "server"), &target.config).unwrap();
        target
    }

    // #112: a name taken by another file stops the update before anything changes.
    #[test]
    fn a_taken_new_name_leaves_the_core_unchanged() {
        let fixture = Fixture::new();
        let target = official_paper(&fixture, "paper-26.2-112.jar");
        fs::write(target.directory.join("paper-26.2-134.jar"), b"someone else's file").unwrap();
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        assert_eq!(install_verified(&fixture.0, "server", "update", &profile(b"first", "112").sha256, &candidate, &profile(b"second", "134"))
            .unwrap_err(), "CoreFileNameTaken");
        assert_eq!(fs::read(target.directory.join("paper-26.2-112.jar")).unwrap(), b"first");
        assert_eq!(fs::read(target.directory.join("paper-26.2-134.jar")).unwrap(), b"someone else's file");
        assert!(!target.store().exists());
    }

    // #112: when the old name cannot be removed, the update stays pending with
    // both files; reconciling removes the old file and keeps the new name.
    #[test]
    fn an_interrupted_rename_is_completed_by_reconcile() {
        let fixture = Fixture::new();
        let target = official_paper(&fixture, "paper-26.2-112.jar");
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        let old = target.directory.join("paper-26.2-112.jar");
        // A reader that does not share deletion keeps the old name in place.
        let reader = OpenOptions::new().read(true).share_mode(1).open(&old).unwrap();
        let error = install_verified(&fixture.0, "server", "update", &profile(b"first", "112").sha256, &candidate, &profile(b"second", "134"))
            .unwrap_err();
        assert!(error.starts_with("CoreMaintenancePending"), "{error}");
        drop(reader);
        assert!(old.exists() && target.directory.join("paper-26.2-134.jar").exists());
        assert!(assert_start_allowed(&target.directory).is_err());
        let result = dispatch(&fixture.0, "core-reconcile", &["server".into(), "update".into()]).unwrap().unwrap();
        assert_eq!(result["outcome"], "applied");
        assert!(!old.exists(), "the old core file is removed");
        assert_eq!(fs::read(target.directory.join("paper-26.2-134.jar")).unwrap(), b"second");
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file.as_deref(), Some("paper-26.2-134.jar"));
        assert!(assert_start_allowed(&target.directory).is_ok());
        // The restore brings the old name back, with no extra core file.
        let args = ["server".into(), "undo".into(), profile(b"second", "134").sha256, "update".into()];
        dispatch(&fixture.0, "core-restore", &args).unwrap().unwrap();
        let jars: Vec<_> = fs::read_dir(&target.directory).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".jar")).collect();
        assert_eq!(jars, ["paper-26.2-112.jar"]);
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file.as_deref(), Some("paper-26.2-112.jar"));
    }

    // #112: a cross-version Velocity change renames an official name too.
    #[test]
    fn velocity_cross_version_change_renames_an_official_name() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        let directory = target.directory.clone();
        fs::remove_file(directory.join("server.properties")).unwrap();
        fs::rename(directory.join("server.jar"), directory.join("velocity-4.2.1-SNAPSHOT-43.jar")).unwrap();
        let velocity = |bytes: &[u8], version: &str, build: &str| CoreProfile {
            family: "VELOCITY".into(), minecraft: version.into(), ..profile(bytes, build) };
        target.config.core_file = Some("velocity-4.2.1-SNAPSHOT-43.jar".into());
        target.config.core_profile = Some(velocity(b"first", "4.2.1-SNAPSHOT", "43"));
        save(&record_path(&fixture.0, "server"), &target.config).unwrap();
        fs::write(directory.join("velocity.toml"), format!("bind = \"127.0.0.1:{}\"\n", target.config.port)).unwrap();
        let (before, after) = (velocity(b"first", "4.2.1-SNAPSHOT", "43"), velocity(b"second", "4.3.1-SNAPSHOT", "52"));
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        install_cross_version(&fixture.0, "server", "cross", &before.sha256, &candidate, &after, &no_progress).unwrap();
        assert_eq!(fs::read(directory.join("velocity-4.3.1-SNAPSHOT-52.jar")).unwrap(), b"second");
        assert!(!directory.join("velocity-4.2.1-SNAPSHOT-43.jar").exists());
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file.as_deref(), Some("velocity-4.3.1-SNAPSHOT-52.jar"));
        let args = ["server".into(), "undo".into(), after.sha256.clone(), "cross".into()];
        dispatch(&fixture.0, "core-restore", &args).unwrap().unwrap();
        assert_eq!(fs::read(directory.join("velocity-4.2.1-SNAPSHOT-43.jar")).unwrap(), b"first");
        assert!(!directory.join("velocity-4.3.1-SNAPSHOT-52.jar").exists());
        assert_eq!(instance(&fixture.0, "server").unwrap().core_file.as_deref(), Some("velocity-4.2.1-SNAPSHOT-43.jar"));
    }

    // #62: A and B share one stored core and B runs. Updating stopped A only
    // changes A's name; B keeps reading the old bytes, which nobody can write.
    #[test]
    fn a_stopped_instance_updates_while_a_peer_runs_on_the_same_shared_core() {
        let fixture = Fixture::new();
        let target = fixture.workspace();
        let first = profile(b"first", "112");
        let source = fixture.0.join("first.jar");
        fs::write(&source, b"first").unwrap();
        let a_jar = target.jar();
        fs::remove_file(&a_jar).unwrap();
        assert_eq!(shared_core::place(&fixture.0, &source, &first.sha256, &a_jar).unwrap(), shared_core::Placement::Linked);
        let peer = fixture.0.join("instances").join("peer");
        fs::create_dir(&peer).unwrap();
        let b_jar = peer.join("server.jar");
        shared_core::place(&fixture.0, &source, &first.sha256, &b_jar).unwrap();
        let stored = fixture.0.join("shared-cores").join(format!("{}.jar", first.sha256));
        assert_eq!(shared_core::names(&stored).unwrap(), 3, "stored once, named by A and B");
        assert!(shared_core::read_only(&a_jar), "every name of a stored core is read-only");
        assert_eq!(shared_core::users(&fixture.0, &a_jar, &first.sha256), Some(2));
        // B runs: its Host holds the core open for reading and removing names only.
        let running = shared_core::open_for_launch(&b_jar, Some(&first.sha256)).unwrap();
        assert!(OpenOptions::new().write(true).open(&b_jar).is_err(), "no one writes a running core");
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        let second = profile(b"second", "134");
        install_verified(&fixture.0, "server", "update", &first.sha256, &candidate, &second).unwrap();
        assert_eq!(fs::read(&a_jar).unwrap(), b"second");
        assert_eq!(fs::read(&b_jar).unwrap(), b"first", "the running peer keeps its bytes");
        assert_eq!(shared_core::users(&fixture.0, &a_jar, &second.sha256), Some(1));
        assert_eq!(shared_core::users(&fixture.0, &b_jar, &first.sha256), Some(1));
        let backup = target.store().join("update").join("before.jar");
        assert_eq!(shared_core::names(&backup).unwrap(), 1, "a backup is a separate copy");
        // A restore names the stored old core again.
        let args = ["server".into(), "undo".into(), second.sha256.clone(), "update".into()];
        dispatch(&fixture.0, "core-restore", &args).unwrap().unwrap();
        assert_eq!(shared_core::users(&fixture.0, &a_jar, &first.sha256), Some(2));
        drop(running);
        // A start refuses a shared core whose bytes differ from the registration.
        assert_eq!(shared_core::open_for_launch(&b_jar, Some(&second.sha256)).unwrap_err(), "SharedCoreDigestMismatch");
        assert!(shared_core::unused(&fixture.0, &shared_core::registered(&fixture.0)).unwrap().iter().any(|core| core.path.ends_with(format!("{}.jar", second.sha256))),
            "the core that no instance names any more can be cleared");
        assert_eq!(shared_core::remove_unused(&fixture.0, &first.sha256).unwrap_err(), "SharedCoreInUse");
        shared_core::remove_unused(&fixture.0, &second.sha256).unwrap();
        assert!(shared_core::stored(&fixture.0, &second.sha256).unwrap().is_none());
    }

    // #62: the Restart Manager reports a process that opened another name of
    // the same file. A peer's live run on the shared core does not make this
    // folder's core "in use"; for the peer's own folder it still does.
    #[test]
    fn a_peer_running_on_the_shared_core_does_not_block_this_folder() {
        let fixture = Fixture::new();
        let target = fixture.workspace();
        let source = fixture.0.join("first.jar");
        fs::write(&source, b"first").unwrap();
        let sha = profile(b"first", "112").sha256;
        fs::remove_file(target.jar()).unwrap();
        shared_core::place(&fixture.0, &source, &sha, &target.jar()).unwrap();
        let peer_directory = fixture.0.join("instances").join("peer");
        fs::create_dir(&peer_directory).unwrap();
        let peer_jar = peer_directory.join("server.jar");
        shared_core::place(&fixture.0, &source, &sha, &peer_jar).unwrap();
        let mut peer = target.config.clone();
        peer.name = "peer".into();
        save(&record_path(&fixture.0, "peer"), &peer).unwrap();
        let child = core_artifact::tests::Holder::hold(&peer_jar);
        let seen = core_artifact::holders(&target.jar()).unwrap().iter().any(|(pid, _)| *pid == child.id());
        let unknown = core_artifact::assert_unused(&fixture.0, &target.jar());
        let runs = fixture.0.join("runs").join("peer");
        fs::create_dir_all(&runs).unwrap();
        let run = Run { id: "peer-run".into(), host: identity(std::process::id()).unwrap().unwrap(), java: identity(child.id()).unwrap().unwrap() };
        save(&runs.join("identity.json"), &run).unwrap();
        let shared = core_artifact::assert_unused(&fixture.0, &target.jar());
        let own = core_artifact::assert_unused(&fixture.0, &peer_jar);
        drop(child);
        assert!(seen, "another name of the file is reported");
        assert_eq!(unknown.unwrap_err(), "CoreInUse", "an unknown holder still counts");
        shared.unwrap();
        assert_eq!(own.unwrap_err(), "CoreInUse", "the peer's own folder is in use");
    }

    // #62 with #112: an official name follows the update and stays a name of
    // the stored core; the old name of the shared file is simply removed.
    #[test]
    fn a_renamed_update_names_the_new_shared_core() {
        let fixture = Fixture::new();
        let target = official_paper(&fixture, "paper-26.2-112.jar");
        let first = profile(b"first", "112");
        let source = fixture.0.join("first.jar");
        fs::write(&source, b"first").unwrap();
        let old = target.directory.join("paper-26.2-112.jar");
        fs::remove_file(&old).unwrap();
        shared_core::place(&fixture.0, &source, &first.sha256, &old).unwrap();
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        let second = profile(b"second", "134");
        install_verified(&fixture.0, "server", "update", &first.sha256, &candidate, &second).unwrap();
        let new = target.directory.join("paper-26.2-134.jar");
        assert!(!old.exists());
        assert_eq!(shared_core::users(&fixture.0, &new, &second.sha256), Some(1));
        assert_eq!(shared_core::names(&fixture.0.join("shared-cores").join(format!("{}.jar", first.sha256))).unwrap(), 1);
    }

    // #41: an unverified Purpur can be updated once its build is known by the
    // official MD5; the update registers it as verified, and it restores.
    #[test]
    fn unverified_purpur_updates_to_a_verified_registration_and_restores() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        let purpur = |bytes: &[u8], build: &str| CoreProfile { family: "PURPUR".into(), minecraft: "26.3".into(), ..profile(bytes, build) };
        target.config.core_profile = Some(CoreProfile { unverified: true, ..purpur(b"first", "") });
        save(&record_path(&fixture.0, "server"), &target.config).unwrap();
        let state_now = state(&fixture.0, "server").unwrap();
        assert_eq!((&state_now["canWrite"], &state_now["installed"]), (&json!(true), &Value::Null));
        assert_eq!(state_now["identified"], json!({"family":"PURPUR","minecraft":"26.3","build":null}));
        let candidate = fixture.0.join("purpur-26.3-2660.jar");
        fs::write(&candidate, b"second").unwrap();
        let (before, after) = (purpur(b"first", "2634"), purpur(b"second", "2660"));
        // Without the matched build the core stays unverified, as before.
        assert_eq!(install_verified(&fixture.0, "server", "plain", &before.sha256, &candidate, &after).unwrap_err(),
            "CoreProfileUnverified");
        let paper = CoreProfile { family: "PAPER".into(), ..before.clone() };
        assert_eq!(install_identified(&fixture.0, "server", "wrong", &before.sha256, &candidate, &paper, &after, &no_progress, || Ok(()))
            .unwrap_err(), "CoreProfileUnverified");
        install_identified(&fixture.0, "server", "purpur", &before.sha256, &candidate, &before, &after, &no_progress, || Ok(()))
            .unwrap();
        let registered = instance(&fixture.0, "server").unwrap().core_profile.unwrap();
        assert_eq!((registered.build.as_str(), registered.unverified), ("2660", false));
        let state_now = state(&fixture.0, "server").unwrap();
        assert_eq!(state_now["installed"]["build"], "2660");
        assert_eq!(state_now["backups"][0]["profile"]["build"], "2634");
        let args = ["server".into(), "purpur-restore".into(), after.sha256.clone(), "purpur".into()];
        dispatch(&fixture.0, "core-restore", &args).unwrap().unwrap();
        assert_eq!(fs::read(target.jar()).unwrap(), b"first");
        assert_eq!(state(&fixture.0, "server").unwrap()["installed"]["build"], "2634");
    }

    // A short read-only reader of the destination (the list hashing a core it
    // cannot identify offline, or a virus scanner) must not fail a replacement.
    #[test]
    fn replacement_waits_for_a_short_reader_of_the_destination() {
        let fixture = Fixture::new();
        let (source, destination) = (fixture.0.join("next.jar"), fixture.0.join("server.jar"));
        fs::write(&destination, b"old").unwrap();
        fs::write(&source, b"new").unwrap();
        let reader = File::open(&destination).unwrap();
        let held = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(reader);
        });
        move_durable(&source, &destination, true).unwrap();
        held.join().unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"new");
        // A reader that stays open is still reported, after a bounded wait.
        fs::write(&source, b"newer").unwrap();
        let _reader = File::open(&destination).unwrap();
        assert!(move_durable(&source, &destination, true).is_err());
    }

    // #41: an imported Purpur usually has no registered profile; what its JAR
    // states is enough to allow the update, never another family.
    #[test]
    fn unregistered_purpur_is_writable_by_its_own_claim() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        target.config.core_profile = None;
        save(&record_path(&fixture.0, "server"), &target.config).unwrap();
        let list = "versions\ta\tb\tc\t26.2/server-26.2.jar\t26.2/server.patch\t26.2/purpur-26.2.jar\n";
        core_artifact::tests::jar_with(&target.jar(), &[("META-INF/patches.list", list.as_bytes())]);
        let state_now = state(&fixture.0, "server").unwrap();
        assert_eq!(state_now["identified"], json!({"family":"PURPUR","minecraft":"26.2","build":null}));
        assert_eq!(state_now["reason"], Value::Null);
        let paper = list.replace("purpur-26.2", "paper-26.2");
        core_artifact::tests::jar_with(&target.jar(), &[("META-INF/patches.list", paper.as_bytes())]);
        assert_eq!(state(&fixture.0, "server").unwrap()["reason"], "CoreProfileUnverified");
    }

    // #41: a confirmed cross-version change keeps velocity.toml and
    // forwarding.secret with the request; its restore puts them back.
    #[test]
    fn velocity_cross_version_change_backs_up_and_restores_proxy_files() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        let directory = target.directory.clone();
        fs::remove_file(directory.join("server.properties")).unwrap();
        let velocity = |bytes: &[u8], version: &str, build: &str| CoreProfile {
            family: "VELOCITY".into(), minecraft: version.into(), ..profile(bytes, build) };
        target.config.core_profile = Some(velocity(b"first", "4.2.1-SNAPSHOT", "43"));
        save(&record_path(&fixture.0, "server"), &target.config).unwrap();
        let toml = format!("bind = \"127.0.0.1:{}\"\nconfig-version = \"2.7\"\n", target.config.port);
        fs::write(directory.join("velocity.toml"), &toml).unwrap();
        fs::write(directory.join("forwarding.secret"), b"secret-a").unwrap();
        let (before, after) = (velocity(b"first", "4.2.1-SNAPSHOT", "43"), velocity(b"second", "4.3.1", "45"));
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        // A plain install never crosses versions; a cross-version one must.
        assert_eq!(install_verified(&fixture.0, "server", "plain", &before.sha256, &candidate, &after).unwrap_err(),
            "CoreCandidateIncompatible");
        let same = velocity(b"second", "4.2.1-SNAPSHOT", "45");
        assert_eq!(install_cross_version(&fixture.0, "server", "same", &before.sha256, &candidate, &same, &no_progress).unwrap_err(),
            "CoreCandidateIncompatible");
        install_cross_version(&fixture.0, "server", "cross", &before.sha256, &candidate, &after, &no_progress).unwrap();
        let saved = target.store().join("cross").join(PROXY_BACKUP);
        assert_eq!(fs::read_to_string(saved.join("velocity.toml")).unwrap(), toml);
        assert_eq!(fs::read(saved.join("forwarding.secret")).unwrap(), b"secret-a");
        assert_eq!(state(&fixture.0, "server").unwrap()["installed"]["minecraft"], "4.3.1");
        // The new version rewrites its files; the restore puts back the old ones.
        let migrated = format!("bind = \"127.0.0.1:{}\"\nconfig-version = \"2.8\"\n", target.config.port);
        fs::write(directory.join("velocity.toml"), &migrated).unwrap();
        fs::write(directory.join("forwarding.secret"), b"secret-b").unwrap();
        let backups = state(&fixture.0, "server").unwrap()["backups"].clone();
        assert_eq!((&backups[0]["id"], &backups[0]["crossVersion"]), (&json!("cross"), &json!(true)));
        let args = ["server".into(), "undo".into(), after.sha256.clone(), "cross".into()];
        dispatch(&fixture.0, "core-restore", &args).unwrap().unwrap();
        assert_eq!(fs::read(target.jar()).unwrap(), b"first");
        assert_eq!(fs::read_to_string(directory.join("velocity.toml")).unwrap(), toml);
        assert_eq!(fs::read(directory.join("forwarding.secret")).unwrap(), b"secret-a");
        assert_eq!(state(&fixture.0, "server").unwrap()["installed"]["minecraft"], "4.2.1-SNAPSHOT");
        // The restore kept the newer files, so undoing it brings them back.
        assert_eq!(fs::read(target.store().join("undo").join(PROXY_BACKUP).join("forwarding.secret")).unwrap(), b"secret-b");
        // Paper never crosses Minecraft versions, even through this entry.
        let paper = (profile(b"a", "1"), CoreProfile { minecraft: "26.3".into(), ..profile(b"b", "2") });
        let action = Action::Install { candidate_sha256: paper.1.sha256.clone(), cross_version: true };
        assert_eq!(verify_pair(&paper.0, &paper.1, &action).unwrap_err(), "CoreCandidateIncompatible");
    }

    // #60: the dialog names each step after the download.
    #[test]
    fn install_and_restore_report_verify_backup_and_replace_in_order() {
        let fixture = Fixture::new();
        fixture.workspace();
        let candidate = fixture.0.join("candidate.jar");
        fs::write(&candidate, b"second").unwrap();
        let (before, after) = (profile(b"first", "112"), profile(b"second", "134"));
        let steps = std::cell::RefCell::new(Vec::new());
        let record = |step| steps.borrow_mut().push(step);
        install_verified_guarded(&fixture.0, "server", "update", &before.sha256, &candidate, &after, &record, || Ok(()))
            .unwrap();
        use CoreUpdatePhase::*;
        assert_eq!(steps.take(), [Verifying, BackingUp, Replacing]);
        let args = ["server".into(), "restore".into(), after.sha256.clone(), "update".into()];
        dispatch_with_progress(&fixture.0, "core-restore", &args, &record).unwrap().unwrap();
        assert_eq!(steps.take(), [Verifying, BackingUp, Replacing]);
        // A rejected candidate stops at verification and never backs up.
        fs::write(&candidate, b"tampered").unwrap();
        let third = profile(b"third", "140");
        assert!(install_verified_guarded(&fixture.0, "server", "bad", &before.sha256, &candidate, &third, &record, || Ok(()))
            .is_err());
        assert_eq!(steps.take(), [Verifying]);
    }

    #[test]
    fn reconciliation_observes_either_side_of_the_atomic_replacement() {
        for outcome in [Outcome::NotApplied, Outcome::Applied] {
            let fixture = Fixture::new();
            let target = fixture.workspace();
            let before = profile(b"first", "112");
            let after = profile(b"second", "134");
            let folder = target.store().join("interrupted");
            fs::create_dir(target.store()).unwrap();
            fs::create_dir(&folder).unwrap();
            let mut next = target.config.clone();
            next.core_profile = Some(after.clone());
            let intent = Intent {
                request: "interrupted".into(),
                action: Action::Install {
                    candidate_sha256: after.sha256.clone(),
                    cross_version: false,
                },
                name: "server".into(),
                directory: target.directory.clone(),
                port: target.config.port,
                registration_revision: registration_revision(&fixture.0, "server").unwrap(),
                intended_record_revision: config_revision(&next).unwrap(),
                before,
                after,
                created_at: epoch_ms(),
                // A request recorded before #112 states no file names.
                before_file: None,
                after_file: None,
            };
            write_durable(&target.store().join(PENDING), &intent, false).unwrap();
            assert!(assert_start_allowed(&target.directory).is_err());
            fs::write(target.jar(), b"unknown contents").unwrap();
            assert!(reconcile(&fixture.0, "server", "interrupted")
                .unwrap_err()
                .contains("CoreMaintenanceResultUnconfirmed"));
            assert!(assert_start_allowed(&target.directory).is_err());
            fs::write(folder.join("before.jar"), b"first").unwrap();
            fs::write(
                target.jar(),
                if outcome == Outcome::Applied {
                    b"second".as_slice()
                } else {
                    b"first".as_slice()
                },
            )
            .unwrap();
            let result = reconcile(&fixture.0, "server", "interrupted").unwrap();
            assert_eq!(result["outcome"], json!(outcome));
            assert_eq!(
                reconcile(&fixture.0, "server", "interrupted").unwrap(),
                result
            );
            assert!(assert_start_allowed(&target.directory).is_ok());
        }
    }

    #[test]
    fn enforces_same_family_version_and_newer_build_for_updates() {
        let before = profile(b"first", "112");
        let mut after = profile(b"second", "134");
        let action = Action::Install {
            candidate_sha256: after.sha256.clone(),
            cross_version: false,
        };
        assert!(verify_pair(&before, &after, &action).is_ok());
        after.minecraft = "26.3".into();
        assert_eq!(
            verify_pair(&before, &after, &action).unwrap_err(),
            "CoreCandidateIncompatible"
        );
        after.minecraft = before.minecraft.clone();
        after.build = "110".into();
        assert_eq!(
            verify_pair(&before, &after, &action).unwrap_err(),
            "CoreCandidateIsNotNewer"
        );
    }

    #[test]
    fn rejects_occupied_port_and_import_without_clean_release_evidence() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, target.config.port)).unwrap();
        assert!(target.stopped(&fixture.0).is_err());
        drop(listener);
        target.config.core_local_create = false;
        assert_eq!(
            target.stopped(&fixture.0).unwrap_err(),
            "CoreStopEvidenceMissing"
        );
    }

    #[test]
    fn rejects_remote_artifact_paths_without_opening_them() {
        let source = Path::new(r"\\remote\share\server.jar");
        assert_eq!(
            candidate_path(source).unwrap_err(),
            "CoreCandidateMustBeLocal"
        );
    }

    // #48: an unverified Folia shows the version its JAR states, but stays
    // read-only until it is verified.
    #[test]
    fn state_reports_the_offline_identity_of_an_unverified_core() {
        let fixture = Fixture::new();
        let target = fixture.workspace();
        assert!(state(&fixture.0, "server").unwrap()["identified"].is_null());
        let folia = "META-INF/libraries/dev/folia/folia-api/26.3.build.28-stable/folia-api-26.3.build.28-stable.jar";
        fs::write(target.jar(), core_identity::zip(&[folia])).unwrap();
        let state = state(&fixture.0, "server").unwrap();
        assert!(state["installed"].is_null());
        assert_eq!(state["identified"], json!({"family":"Folia","minecraft":"26.3","build":"28"}));
        assert_eq!((&state["canWrite"], &state["reason"]), (&json!(false), &json!("CoreProfileUnverified")));
    }

    // #166: everything except core updates uses the version the core states,
    // even when it is not in the built-in list.
    #[test]
    fn known_profile_accepts_an_unlisted_core_but_not_a_changed_one() {
        let fixture = Fixture::new();
        let mut target = fixture.workspace();
        let jar = target.directory.join("server.jar");
        core_artifact::tests::jar_with(&jar, &[("META-INF/versions.list", b"0c45 *spigot-26.3-R0.1-SNAPSHOT.jar\n")]);
        let sha = content_revision::file_revision(&jar).unwrap();
        // Nothing registered: the JAR's own statement, marked unverified.
        target.config.core_profile = None;
        let stated = known_profile(&target.config, &jar, sha.clone()).unwrap();
        assert_eq!((stated.family.as_str(), stated.minecraft.as_str(), stated.unverified), ("SPIGOT", "26.3", true));
        assert!(trusted_profile(&target.config, sha.clone()).is_none(), "core updates still need a verified core");
        // A registered unverified profile of this exact file is used as is.
        let registered = CoreProfile { family: "SPIGOT".into(), minecraft: "26.3".into(), build: String::new(),
            sha256: sha.clone(), unverified: true, java: Some(25) };
        target.config.core_profile = Some(registered.clone());
        assert_eq!(known_profile(&target.config, &jar, sha.clone()).unwrap().java, Some(25));
        // A profile registered for another file means the core changed.
        target.config.core_profile = Some(CoreProfile { sha256: "0".repeat(64), ..registered });
        assert!(known_profile(&target.config, &jar, sha).is_none());
    }
}
