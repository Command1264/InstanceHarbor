//! Optional test preparation of a new server (#144): a test permission plugin,
//! a project plugin, the world type and the `prepare.json` record. These were
//! the `prepare` command and are now fields of a `create` draft.
use super::*;

const FLAT_GENERATOR: &str = r#"{"layers":[{"block":"minecraft:bedrock","height":1},{"block":"minecraft:dirt","height":2},{"block":"minecraft:grass_block","height":1}],"biome":"minecraft:plains","features":false,"lakes":false}"#;
pub(super) const RECORD: &str = "prepare.json";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) enum WorldType {
    Flat,
    Normal,
}

/// The draft fields this module reads.
pub(super) struct Request<'a> {
    pub(super) permission_jar: Option<&'a str>,
    pub(super) plugin_jar: Option<&'a str>,
    pub(super) plugin_sha256: Option<&'a str>,
    pub(super) world_type: Option<WorldType>,
    pub(super) profile: Option<&'a str>,
}

impl Request<'_> {
    fn requested(&self) -> bool {
        self.permission_jar.is_some() || self.plugin_jar.is_some() || self.plugin_sha256.is_some()
            || self.world_type.is_some() || self.profile.is_some()
    }
}

/// Verified files and choices of one creation's test preparation.
pub(super) struct Assets {
    plugin: Option<(PathBuf, String)>,
    permission: Option<test_permissions::PinnedArtifact>,
    world_type: Option<WorldType>,
    profile: Option<String>,
}

impl Assets {
    pub(super) fn permission_staged(&self) -> bool {
        self.permission.is_some()
    }

    pub(super) fn summary(&self) -> Value {
        json!({
            "permissionSha256":self.permission.as_ref().map(test_permissions::PinnedArtifact::sha256),
            "pluginSha256":self.plugin.as_ref().map(|(_, hash)| hash),
            "worldType":self.world_type, "profile":self.profile,
        })
    }
}

/// Checks the requested files against `core`. `None` when the draft asks for
/// no test preparation, so a plain creation writes no `prepare.json`.
pub(super) fn verify(request: &Request, core: &CoreProfile) -> Result<Option<Assets>> {
    if !request.requested() {
        return Ok(None);
    }
    if let Some(id) = request.profile {
        agent_profiles::validate(id, core)?;
    }
    let plugin = match (request.plugin_jar, request.plugin_sha256) {
        (None, None) => None,
        (Some(path), Some(expected)) => {
            let expected = expected.to_ascii_lowercase();
            if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("InvalidCreationPluginDigest".into());
            }
            let source = local_jar(path)?;
            if content_revision::file_revision(&source)? != expected {
                return Err("CreationPluginDigestMismatch".into());
            }
            Some((source, expected))
        }
        _ => return Err("CreationPluginIncomplete".into()),
    };
    let permission = request.permission_jar
        .map(|path| test_permissions::preflight(&local_jar(path)?, core))
        .transpose()?;
    Ok(Some(Assets { plugin, permission, world_type: request.world_type, profile: request.profile.map(str::to_owned) }))
}

/// Copies the plugins and sets the world type. Runs before test administrators
/// are seeded, because their LuckPerms data needs the `plugins` folder.
pub(super) fn stage(stage: &Path, core: &CoreProfile, assets: &Assets) -> Result<()> {
    if let Some(permission) = &assets.permission {
        test_permissions::stage(stage, permission)?;
    }
    if let Some((source, expected)) = &assets.plugin {
        let plugins = stage.join("plugins");
        match fs::create_dir(&plugins) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(fail(error)),
        }
        let plugins = child_directory(stage, "plugins")?;
        core_maintenance::copy_verified(source, &plugins.join("project-plugin.jar"), expected)?;
    }
    if let Some(world_type) = assets.world_type {
        set_world_type(stage, core, world_type)?;
    }
    Ok(())
}

fn set_world_type(stage: &Path, core: &CoreProfile, world_type: WorldType) -> Result<()> {
    let properties = stage.join("server.properties");
    let existing = fs::read_to_string(&properties).map_err(fail)?;
    let legacy = matches!(core.minecraft.as_str(), "1.8.8" | "1.12.2" | "1.14" | "1.14.4" | "1.16.5");
    let level = match (world_type, legacy) {
        (WorldType::Flat, true) => "FLAT",
        (WorldType::Flat, false) => "minecraft:flat",
        (WorldType::Normal, true) => "DEFAULT",
        (WorldType::Normal, false) => "minecraft:normal",
    };
    let mut settings = existing
        .lines()
        .filter(|line| !line.starts_with("level-type=") && !line.starts_with("generator-settings="))
        .collect::<Vec<_>>()
        .join("\n");
    settings.push_str(&format!("\nlevel-type={level}\n"));
    if level == "minecraft:flat" {
        settings.push_str(&format!("generator-settings={FLAT_GENERATOR}\n"));
    }
    fs::write(properties, settings).map_err(fail)
}

/// Writes `prepare.json` in the shape `prepare` wrote, so diagnostics, an
/// Agent rebuild and older versions read servers from both paths alike.
pub(super) struct Record<'a> {
    pub(super) root: &'a Path,
    pub(super) target: &'a Path,
    pub(super) name: &'a str,
    pub(super) work: &'a str,
    pub(super) port: u16,
    pub(super) core: &'a CoreProfile,
    pub(super) administrators: Option<usize>,
}

pub(super) fn write_record(stage: &Path, record: &Record, assets: &Assets) -> Result<()> {
    let audience = if test_admins::agent_path(record.root, record.target) { "Agent" } else { "Human" };
    let project = record.target.parent().and_then(Path::file_name).and_then(|name| name.to_str())
        .ok_or("InvalidCreationName")?;
    let mut manifest = json!({
        "schemaVersion":1, "audience":audience, "project":project, "instance":record.name,
        "managedId":record.name, "port":record.port, "core":record.core,
        "worldType":assets.world_type,
        "permissionSha256":assets.permission.as_ref().map(test_permissions::PinnedArtifact::sha256),
        "pluginSha256":assets.plugin.as_ref().map(|(_, hash)| hash),
        "requestId":record.work,
    });
    if let Some(count) = record.administrators {
        manifest["testAdministrators"] = json!(count);
    }
    if let Some(profile) = &assets.profile {
        manifest["profile"] = json!(profile);
    }
    save(&stage.join(RECORD), &manifest)
}

/// Whether `metadata` is the `prepare.json` of the Agent test server `name`.
pub(super) fn matches_agent(name: &str, metadata: &Value) -> bool {
    metadata["schemaVersion"] == 1 && metadata["audience"] == "Agent" && metadata["managedId"] == name
}

/// A JAR the caller names by its absolute path.
pub(super) fn local_jar(raw: &str) -> Result<PathBuf> {
    let path = scan_policy::rule_path(Path::new(""), raw)?;
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
    {
        return Err("InvalidLocalJar".into());
    }
    no_redirect(&path)?;
    if !fs::metadata(&path).map_err(fail)?.is_file() {
        return Err("InvalidLocalJar".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core(minecraft: &str) -> CoreProfile {
        CoreProfile { unverified: false, java: None, family: "PAPER".into(), minecraft: minecraft.into(),
            build: "1".into(), sha256: "0".repeat(64) }
    }

    #[test]
    fn world_type_replaces_level_settings_by_minecraft_version() {
        let directory = std::env::temp_dir().join(format!("ih-world-type-{}-{}", std::process::id(), clock()));
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("server.properties"), "motd=x\nlevel-type=minecraft:normal\ngenerator-settings={}\n").unwrap();
        set_world_type(&directory, &core("26.3"), WorldType::Flat).unwrap();
        let modern = fs::read_to_string(directory.join("server.properties")).unwrap();
        assert!(modern.contains("motd=x\nlevel-type=minecraft:flat\ngenerator-settings={\"layers\""));
        assert_eq!(modern.matches("level-type=").count(), 1);
        set_world_type(&directory, &core("1.8.8"), WorldType::Normal).unwrap();
        let legacy = fs::read_to_string(directory.join("server.properties")).unwrap();
        assert!(legacy.contains("level-type=DEFAULT") && !legacy.contains("generator-settings="));
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn plain_drafts_need_no_preparation_and_a_plugin_needs_both_fields() {
        let none = Request { permission_jar: None, plugin_jar: None, plugin_sha256: None, world_type: None, profile: None };
        assert!(verify(&none, &core("26.3")).unwrap().is_none());
        let half = Request { plugin_sha256: Some(&"a".repeat(64)), ..none };
        assert_eq!(verify(&half, &core("26.3")).err().unwrap(), "CreationPluginIncomplete");
        let world = Request { plugin_sha256: None, world_type: Some(WorldType::Normal), ..half };
        assert_eq!(verify(&world, &core("26.3")).unwrap().unwrap().summary()["worldType"], "Normal");
        for unsafe_path in ["relative.jar", "C:\\folder\\not-a-jar.txt"] {
            assert!(local_jar(unsafe_path).is_err());
        }
    }

    #[test]
    fn only_the_agent_record_of_the_same_name_matches() {
        let record = json!({"schemaVersion":1,"audience":"Agent","project":"Lobby","instance":"a","managedId":"a"});
        assert!(matches_agent("a", &record));
        assert!(!matches_agent("b", &record));
        assert!(!matches_agent("a", &json!({"schemaVersion":1,"audience":"Human","managedId":"a"})));
    }
}
