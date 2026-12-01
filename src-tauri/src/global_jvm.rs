//! Global memory and JVM options (#150).
//!
//! An instance field left empty uses the global value; a global value left
//! empty uses the built-in default (256/1024 MiB, the GC Java chooses, no
//! advanced flags). Advanced flags are one field: an instance list replaces
//! the global list instead of being merged with it.
//!
//! The values live in their own file. `global-java.json` and the instance
//! records reject unknown fields in 1.3.0, so a new field there would stop a
//! rolled-back 1.3.0 from reading them. 1.3.0 never reads this file and keeps
//! starting servers with its built-in defaults.
use super::*;

const SETTINGS_FILE: &str = "global-jvm.json";
const MAX_SETTINGS_BYTES: usize = 8192;
pub(super) const DEFAULT_MIN_MIB: u32 = 256;
pub(super) const DEFAULT_MAX_MIB: u32 = 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    min_mib: Option<u32>,
    max_mib: Option<u32>,
    gc: Option<GarbageCollector>,
    #[serde(default)]
    advanced: Vec<String>,
    revision: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Source {
    Instance,
    Global,
    Default,
}

impl Source {
    fn code(self) -> &'static str {
        match self {
            Source::Instance => "instance",
            Source::Global => "global",
            Source::Default => "default",
        }
    }
}

/// The options an instance starts with, and where each one came from.
pub(super) struct Effective {
    jvm: Jvm,
    min: Source,
    max: Source,
    gc: Source,
    advanced: Source,
}

fn pick<T: Clone>(instance: Option<T>, global: Option<T>) -> (Option<T>, Source) {
    match (instance, global) {
        (Some(value), _) => (Some(value), Source::Instance),
        (None, Some(value)) => (Some(value), Source::Global),
        (None, None) => (None, Source::Default),
    }
}

pub(super) fn merge(instance: Option<&Jvm>, global: &Jvm) -> Effective {
    let own = instance.cloned().unwrap_or_default();
    let (min_mib, min) = pick(own.min_mib, global.min_mib);
    let (max_mib, max) = pick(own.max_mib, global.max_mib);
    let (gc_value, gc) = pick(own.gc, global.gc);
    let (advanced_flags, advanced) = if !own.advanced.is_empty() {
        (own.advanced, Source::Instance)
    } else if !global.advanced.is_empty() {
        (global.advanced.clone(), Source::Global)
    } else {
        (Vec::new(), Source::Default)
    };
    Effective {
        jvm: Jvm { min_mib, max_mib, gc: gc_value, advanced: advanced_flags },
        min,
        max,
        gc,
        advanced,
    }
}

impl Effective {
    /// The JVM arguments on the command line. A memory error names the
    /// merged values and their sources, so the message can say which
    /// setting to change.
    pub(super) fn arguments(&self) -> Result<Vec<String>> {
        self.jvm.arguments().map_err(|error| {
            if error != "InvalidJvmMemory" {
                return error;
            }
            let min = self.jvm.min_mib.unwrap_or(DEFAULT_MIN_MIB);
            let max = self.jvm.max_mib.unwrap_or(DEFAULT_MAX_MIB);
            format!("InvalidJvmMemory:min={min}@{},max={max}@{}", self.min.code(), self.max.code())
        })
    }

    /// Whether anything differs from the built-in defaults. Only then does a
    /// start probe Java with these options first, as before #150.
    pub(super) fn customized(&self) -> bool {
        [self.min, self.max, self.gc, self.advanced].iter().any(|source| *source != Source::Default)
    }
}

/// Field checks for a stored instance, global or profile value. A missing
/// field is not checked here, because its final value depends on the layer
/// below; `Effective::arguments` checks the merged result.
pub(super) fn validate_fields(jvm: &Jvm) -> Result<()> {
    if [jvm.min_mib, jvm.max_mib].into_iter().flatten().any(|value| !(64..=1_048_576).contains(&value)) {
        return Err("InvalidJvmMemory".into());
    }
    if jvm.min_mib.zip(jvm.max_mib).is_some_and(|(min, max)| min > max) {
        return Err("InvalidJvmMemory".into());
    }
    Jvm { min_mib: Some(64), max_mib: Some(64), gc: None, advanced: jvm.advanced.clone() }.arguments()?;
    Ok(())
}

fn load(root: &Path) -> Result<(Jvm, String, bool)> {
    let path = root.join(SETTINGS_FILE);
    let file = match fs::symlink_metadata(&path) {
        Ok(_) => {
            let resolved = retry_shared_file(|| fs::canonicalize(&path))
                .map_err(|error| file_error("resolve", &path, error))?;
            if resolved != path {
                return Err("PathRedirected".into());
            }
            retry_shared_file(|| File::open(&path)).map_err(|error| file_error("read", &path, error))?
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Jvm::default(), content_revision::revision(b"")?, false));
        }
        Err(error) => return Err(file_error("read", &path, error)),
    };
    let mut bytes = Vec::new();
    file.take((MAX_SETTINGS_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| file_error("read", &path, error))?;
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err("InvalidGlobalJvmSettings".into());
    }
    let settings: Jvm = serde_json::from_slice(&bytes).map_err(|_| "InvalidGlobalJvmSettings: global-jvm.json")?;
    validate_fields(&settings).map_err(|_| "InvalidGlobalJvmSettings: global-jvm.json")?;
    Ok((settings, content_revision::revision(&bytes)?, true))
}

/// The global options an instance inherits.
pub(super) fn global(root: &Path) -> Result<Jvm> {
    load(root).map(|(settings, _, _)| settings)
}

/// The options `instance` starts with under the current global settings.
pub(super) fn effective(root: &Path, instance: Option<&Jvm>) -> Result<Effective> {
    Ok(merge(instance, &global(root)?))
}

fn response(settings: &Jvm, revision: String) -> Value {
    json!({
        "minMib": settings.min_mib,
        "maxMib": settings.max_mib,
        "gc": settings.gc,
        "advanced": settings.advanced,
        "defaults": {"minMib": DEFAULT_MIN_MIB, "maxMib": DEFAULT_MAX_MIB},
        "revision": revision,
    })
}

fn store(root: &Path, raw: &str) -> Result<Value> {
    if raw.len() > MAX_SETTINGS_BYTES {
        return Err("InvalidGlobalJvmSettings".into());
    }
    let edit: Edit = serde_json::from_str(raw).map_err(|_| "InvalidGlobalJvmSettings")?;
    let next = Jvm {
        min_mib: edit.min_mib,
        max_mib: edit.max_mib,
        gc: edit.gc,
        advanced: edit.advanced.iter().map(|flag| flag.trim().to_owned()).filter(|flag| !flag.is_empty()).collect(),
    };
    validate_fields(&next)?;
    // Instances without their own memory use the global value together with
    // the built-in default of the other field, so that pair must be valid too.
    merge(None, &next).arguments()?;
    let _lock = command_lock(root, "global-jvm.lock", false)?;
    let (current, revision, exists) = load(root)?;
    if edit.revision != revision {
        return Err("GlobalJvmConflict".into());
    }
    if next == current {
        return Ok(response(&current, revision));
    }
    let bytes = serde_json::to_vec_pretty(&next).map_err(fail)?;
    publish_json(&root.join(SETTINGS_FILE), &bytes, exists, || {
        let (_, latest, present) = load(root)?;
        if latest != revision || present != exists {
            return Err("GlobalJvmConflict".into());
        }
        Ok(())
    })?;
    let (saved, revision, _) = load(root)?;
    Ok(response(&saved, revision))
}

pub(super) fn dispatch(root: &Path, verb: &str, args: &[String]) -> Option<Result<Value>> {
    Some(match (verb, args) {
        ("global-jvm-settings", []) => load(root).map(|(settings, revision, _)| response(&settings, revision)),
        ("save-global-jvm-settings", [raw]) => store(root, raw),
        ("global-jvm-settings" | "save-global-jvm-settings", _) => Err("InvalidGlobalJvmSettings".into()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jvm(min: Option<u32>, max: Option<u32>, gc: Option<GarbageCollector>, advanced: &[&str]) -> Jvm {
        Jvm { min_mib: min, max_mib: max, gc, advanced: advanced.iter().map(|flag| (*flag).to_owned()).collect() }
    }

    struct Workspace(PathBuf);

    impl Workspace {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("ih-global-jvm-{}-{}", std::process::id(), clock()));
            fs::create_dir(&root).unwrap();
            Self(fs::canonicalize(root).unwrap())
        }

        fn call(&self, verb: &str, args: &[String]) -> Result<Value> {
            dispatch(&self.0, verb, args).unwrap()
        }

        fn save(&self, body: Value) -> Result<Value> {
            let revision = self.call("global-jvm-settings", &[]).unwrap()["revision"].as_str().unwrap().to_owned();
            let mut body = body;
            body["revision"] = json!(revision);
            self.call("save-global-jvm-settings", &[body.to_string()])
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn without_any_setting_the_builtin_defaults_apply() {
        let merged = merge(None, &Jvm::default());
        assert_eq!(merged.arguments().unwrap(), ["-Xms256m", "-Xmx1024m"]);
        assert!(!merged.customized());
        let empty_instance = merge(Some(&Jvm::default()), &Jvm::default());
        assert!(!empty_instance.customized());
    }

    #[test]
    fn empty_instance_fields_use_the_global_values() {
        let global = jvm(Some(512), Some(4096), Some(GarbageCollector::G1), &["-XX:MaxGCPauseMillis=100"]);
        let merged = merge(Some(&jvm(None, Some(2048), None, &[])), &global);
        assert_eq!(
            merged.arguments().unwrap(),
            ["-Xms512m", "-Xmx2048m", "-XX:+UseG1GC", "-XX:MaxGCPauseMillis=100"]
        );
        assert_eq!((merged.min, merged.max, merged.gc, merged.advanced),
            (Source::Global, Source::Instance, Source::Global, Source::Global));
        assert!(merged.customized());
    }

    #[test]
    fn instance_flags_replace_the_global_flags() {
        let global = jvm(None, None, None, &["-XX:MaxGCPauseMillis=100", "-XX:ParallelGCThreads=4"]);
        let merged = merge(Some(&jvm(None, None, None, &["-XX:ConcGCThreads=2"])), &global);
        assert_eq!(merged.arguments().unwrap(), ["-Xms256m", "-Xmx1024m", "-XX:ConcGCThreads=2"]);
    }

    #[test]
    fn a_merged_memory_conflict_names_values_and_sources() {
        let merged = merge(Some(&jvm(Some(2048), None, None, &[])), &jvm(None, Some(1024), None, &[]));
        assert_eq!(merged.arguments().unwrap_err(), "InvalidJvmMemory:min=2048@instance,max=1024@global");
        let defaults = merge(Some(&jvm(Some(2048), None, None, &[])), &Jvm::default());
        assert_eq!(defaults.arguments().unwrap_err(), "InvalidJvmMemory:min=2048@instance,max=1024@default");
    }

    #[test]
    fn field_checks_leave_missing_fields_to_the_merge() {
        validate_fields(&jvm(Some(4096), None, None, &[])).unwrap();
        assert_eq!(validate_fields(&jvm(Some(32), None, None, &[])).unwrap_err(), "InvalidJvmMemory");
        assert_eq!(validate_fields(&jvm(Some(2048), Some(1024), None, &[])).unwrap_err(), "InvalidJvmMemory");
        assert_eq!(validate_fields(&jvm(None, None, None, &["-Xmx1g"])).unwrap_err(), "InvalidJvmOption");
    }

    #[test]
    fn a_workspace_without_the_file_reads_empty_global_settings() {
        let workspace = Workspace::new();
        let read = workspace.call("global-jvm-settings", &[]).unwrap();
        assert_eq!(read["minMib"], Value::Null);
        assert_eq!(read["advanced"], json!([]));
        assert_eq!(read["defaults"], json!({"minMib":256,"maxMib":1024}));
        assert!(!workspace.0.join(SETTINGS_FILE).exists());
    }

    #[test]
    fn saving_writes_only_the_separate_file_and_checks_the_revision() {
        let workspace = Workspace::new();
        let saved = workspace.save(json!({"minMib":null,"maxMib":2048,"gc":"g1","advanced":[" -XX:MaxGCPauseMillis=100 ",""]})).unwrap();
        assert_eq!(saved["maxMib"], 2048);
        assert_eq!(saved["advanced"], json!(["-XX:MaxGCPauseMillis=100"]));
        let stored: Value = serde_json::from_slice(&fs::read(workspace.0.join(SETTINGS_FILE)).unwrap()).unwrap();
        assert_eq!(stored, json!({"minMib":null,"maxMib":2048,"gc":"g1","advanced":["-XX:MaxGCPauseMillis=100"]}));
        assert!(!workspace.0.join("global-java.json").exists());
        let stale = json!({"minMib":null,"maxMib":4096,"gc":null,"revision":"stale"}).to_string();
        assert_eq!(workspace.call("save-global-jvm-settings", &[stale]).unwrap_err(), "GlobalJvmConflict");
        assert_eq!(global(&workspace.0).unwrap().max_mib, Some(2048));
    }

    #[test]
    fn a_global_minimum_above_the_default_maximum_is_refused() {
        let workspace = Workspace::new();
        assert_eq!(
            workspace.save(json!({"minMib":2048,"maxMib":null,"gc":null})).unwrap_err(),
            "InvalidJvmMemory:min=2048@global,max=1024@default"
        );
        assert_eq!(workspace.save(json!({"minMib":null,"maxMib":null,"gc":"zgc"})).unwrap_err(), "InvalidGlobalJvmSettings");
        assert_eq!(workspace.save(json!({"minMib":null,"maxMib":null,"gc":null,"extra":1})).unwrap_err(), "InvalidGlobalJvmSettings");
        assert!(!workspace.0.join(SETTINGS_FILE).exists());
    }

    #[test]
    fn an_unreadable_file_is_reported_instead_of_ignored() {
        let workspace = Workspace::new();
        fs::write(workspace.0.join(SETTINGS_FILE), b"{\"maxMib\":\"big\"}").unwrap();
        assert!(effective(&workspace.0, None).err().unwrap().starts_with("InvalidGlobalJvmSettings"));
    }
}
