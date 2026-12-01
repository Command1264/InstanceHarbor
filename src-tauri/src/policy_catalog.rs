use super::*;

pub(super) const PROFILES: &[(&str, &[&str])] = &[
    (
        "PAPER",
        &[
            "1.14", "1.14.4", "1.20.6", "1.21.8", "26.1.2", "26.2", "26.3",
        ],
    ),
    ("SPIGOT", &["1.8.8", "1.12.2", "1.14", "1.16.5", "26.2"]),
    ("FOLIA", &["26.1.2"]),
];

/// A release version such as `1.8.8`, `1.14` or `26.3`. Snapshots and
/// pre-releases do not parse. It prints the way it was written.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct McVersion {
    parts: [u16; 3],
    len: u8,
}

impl McVersion {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let mut parts = [0; 3];
        let mut len = 0;
        for piece in text.split('.') {
            if len == 3 || piece.is_empty() || piece.len() > 4 || !piece.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parts[len] = piece.parse().ok()?;
            len += 1;
        }
        (len >= 2).then_some(Self { parts, len: len as u8 })
    }

    fn at_least(self, version: [u16; 3]) -> bool {
        self.parts >= version
    }
}

impl std::fmt::Display for McVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts = self.parts[..usize::from(self.len)].iter().map(u16::to_string).collect::<Vec<_>>();
        f.write_str(&parts.join("."))
    }
}

/// Versions between the last checked core without a setting and the first
/// checked core with it are unknown: the field stays closed as unverified.
/// The boundaries come from the strings in the Spigot server JARs 1.8.8 to
/// 26.3 (#166); Paper and Folia share the Minecraft server properties.
#[derive(PartialEq, Eq)]
enum Presence {
    Absent,
    Unknown,
    Present,
}

fn since(version: McVersion, last_without: [u16; 3], first_with: [u16; 3]) -> Presence {
    if version.at_least(first_with) {
        Presence::Present
    } else if version.at_least(last_without) && version.parts != last_without {
        Presence::Unknown
    } else {
        Presence::Absent
    }
}

fn until(version: McVersion, last_with: [u16; 3], first_without: [u16; 3]) -> Presence {
    match since(version, last_with, first_without) {
        Presence::Present => Presence::Absent,
        Presence::Unknown => Presence::Unknown,
        Presence::Absent => Presence::Present,
    }
}

/// The 1.21 releases after 1.21.8 rename the game rules but keep them in
/// level.dat; 26.1 moves them to their own file. Settings for those
/// transitional releases are not checked yet.
const LAST_LEGACY: [u16; 3] = [1, 21, 8];
const FIRST_CURRENT: [u16; 3] = [26, 0, 0];

#[derive(Clone, Copy)]
pub(super) struct Profile {
    pub(super) family: &'static str,
    pub(super) version: McVersion,
}

impl Profile {
    /// Any release of a known family from 1.8.8 on, not only the versions in
    /// `PROFILES`, so a core that is not in the built-in list still gets the
    /// settings of its Minecraft version (#166).
    pub(super) fn resolve(family: &str, version: &str) -> Result<Self> {
        let unknown = || format!("UnknownInitializationProfile: {family} {version}");
        let family = ["PAPER", "SPIGOT", "FOLIA"]
            .into_iter()
            .find(|candidate| candidate.eq_ignore_ascii_case(family))
            .ok_or_else(unknown)?;
        let parsed = McVersion::parse(version).ok_or_else(unknown)?;
        let legacy = parsed.at_least([1, 8, 8]) && parsed.parts <= LAST_LEGACY;
        if !legacy && !parsed.at_least(FIRST_CURRENT) {
            return Err(unknown());
        }
        Ok(Self { family, version: parsed })
    }

    pub(super) fn key(self) -> String {
        format!("{}@{}", self.family, self.version)
    }

    pub(super) fn current_storage(self) -> bool {
        self.version.at_least(FIRST_CURRENT)
    }

    /// `difficulty` and `gamemode` are numbers in server.properties before 1.14.
    pub(super) fn numeric_choices(self) -> bool {
        !self.version.at_least([1, 14, 0])
    }

    /// `level-type` takes namespaced IDs such as `minecraft:flat`.
    pub(super) fn namespaced_level_type(self) -> bool {
        self.version.at_least([1, 20, 6])
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Bool,
    Integer(i32, i32),
    Text(usize),
    Choice(&'static [&'static str]),
}
use Kind::*;

const DIFFICULTY: &[&str] = &["peaceful", "easy", "normal", "hard"];
const GAMEMODE: &[&str] = &["survival", "creative", "adventure", "spectator"];
const WORLD_TYPES: &[&str] = &["Flat", "Normal"];

pub(super) struct Field {
    pub(super) section: &'static str,
    pub(super) key: &'static str,
    label: &'static str,
    kind: Kind,
    common: bool,
}

macro_rules! fields {
    ($( $section:literal { $( $key:literal => $label:literal, $kind:expr, $common:literal; )* } )*) => {
        pub(super) const FIELDS: &[Field] = &[
            $( $( Field { section: $section, key: $key, label: $label, kind: $kind, common: $common }, )* )*
        ];
    };
}

fields! {
    "serverProperties" {
        "allow-nether" => "啟用地獄維度", Bool, true;
        "generate-structures" => "生成結構", Bool, false;
        "spawn-protection" => "重生點保護半徑", Integer(0, 256), true;
        "max-players" => "玩家上限", Integer(1, 1000), true;
        "view-distance" => "視距", Integer(2, 32), true;
        "simulation-distance" => "模擬距離", Integer(2, 32), true;
        "motd" => "伺服器訊息", Text(120), true;
        "difficulty" => "難度", Choice(DIFFICULTY), true;
        "gamemode" => "遊戲模式", Choice(GAMEMODE), true;
        "hardcore" => "極限模式", Bool, false;
        "pvp" => "玩家互相傷害", Bool, false;
        "spawn-animals" => "生成動物", Bool, false;
        "spawn-monsters" => "生成怪物", Bool, false;
        "spawn-npcs" => "生成 NPC", Bool, false;
        "white-list" => "啟用玩家白名單", Bool, false;
        "enable-command-block" => "允許命令方塊", Bool, false;
        "player-idle-timeout" => "閒置踢出分鐘數", Integer(0, 100000), false;
        "max-world-size" => "世界大小上限", Integer(1, 29999984), false;
        "network-compression-threshold" => "封包壓縮門檻", Integer(-1, 65535), false;
        "use-native-transport" => "使用原生網路傳輸", Bool, false;
        "allow-flight" => "允許飛行", Bool, false;
        "force-gamemode" => "強制預設遊戲模式", Bool, false;
        "max-tick-time" => "單刻逾時（毫秒）", Integer(1000, 3600000), false;
        "sync-chunk-writes" => "同步寫入區塊", Bool, false;
        "entity-broadcast-range-percentage" => "實體廣播範圍（%）", Integer(10, 1000), false;
        "enable-status" => "提供伺服器狀態", Bool, false;
        "enforce-whitelist" => "強制白名單", Bool, false;
        "function-permission-level" => "函數權限等級", Integer(1, 4), false;
        "rate-limit" => "封包速率限制", Integer(0, 100000), false;
        "level-seed" => "世界種子", Text(128), false;
        "resource-pack" => "資源包網址", Text(2048), false;
        "resource-pack-sha1" => "資源包 SHA-1", Text(40), false;
        "require-resource-pack" => "要求使用資源包", Bool, false;
        "resource-pack-id" => "資源包 UUID", Text(36), false;
        "resource-pack-prompt" => "資源包提示", Text(256), false;
    }
    "spigot" {
        "view-distance" => "Spigot 視距覆寫", Integer(2, 32), false;
        "simulation-distance" => "Spigot 模擬距離覆寫", Integer(2, 32), false;
        "mob-spawn-range" => "生物生成範圍", Integer(1, 32), false;
        "item-despawn-rate" => "掉落物消失刻數", Integer(1, 1000000), false;
        "arrow-despawn-rate" => "箭矢消失刻數", Integer(1, 1000000), false;
        "trident-despawn-rate" => "三叉戟消失刻數", Integer(1, 1000000), false;
        "max-tnt-per-tick" => "每刻 TNT 上限", Integer(1, 100000), false;
    }
    "gamerules" {
        "advance_time" => "時間流動", Bool, true;
        "spawn_mobs" => "自然生成生物", Bool, true;
        "command_block_output" => "命令方塊輸出", Bool, true;
        "max_entity_cramming" => "實體擠壓上限", Integer(0, 9999), true;
        "allow_entering_nether_using_portals" => "允許經地獄傳送門進入", Bool, true;
    }
    "" {
        "worldType" => "世界類型", Choice(WORLD_TYPES), true;
        "initialTime" => "世界時間", Integer(0, 23999), true;
    }
}

/// Stable codes for why a field cannot be edited. The frontend translates the
/// code; `reason_text` keeps the original Chinese text in the JSON `reason`.
pub(super) const REASONS: &[(&str, &str)] = &[
    ("newWorldOnly", "此項只供新建世界設定。"),
    ("noFieldForVersion", "此核心版本沒有對應的欄位或規則。"),
    ("jvmFlagUnverified", "需要另外確認核心的 JVM 旗標。"),
    ("resourcePackGroup", "資源包網址與驗證資訊需要成組核對。"),
    ("overrideUnverified", "未能從此版本的設定檔核對可寫的覆寫值。"),
    ("effectiveDistance", "需核對核心的有效距離後才能修改此覆寫值。"),
    ("yamlNotWired", "尚未接入 YAML 安全寫入與讀回。"),
    ("ruleReadback", "尚未接入已核對工作階段的遊戲規則讀回。"),
    ("timeReadback", "時間需要獨立確認及工作階段讀回。"),
    ("profileUnknown", "無法核對核心與 Minecraft 版本。"),
    ("versionUnverified", "尚未核對此 Minecraft 版本是否有這個欄位。"),
    ("spigotOverride", "Spigot 可能覆寫此值，需先核對有效設定。"),
    ("noUniqueValue", "找不到唯一的目前值，需先核對設定檔。"),
    ("manualFormat", "此值的格式需要人工處理。"),
    ("valueOutOfFormat", "目前值超出此欄位可核對的格式。"),
];

pub(super) fn reason_text(code: &str) -> &'static str {
    REASONS
        .iter()
        .find(|(candidate, _)| *candidate == code)
        .map_or("", |(_, text)| text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding {
    Properties,
    Yaml(&'static str, &'static str),
    Rule(&'static str),
    WorldType,
    Time,
}

impl Field {
    pub(super) fn id(&self) -> String {
        if self.section.is_empty() {
            self.key.to_owned()
        } else {
            format!("{}.{}", self.section, self.key)
        }
    }

    pub(super) fn binding(&self, profile: Profile) -> Binding {
        match (self.section, self.key, profile.current_storage()) {
            ("spigot", key, _) => Binding::Yaml("spigot.yml", key),
            ("serverProperties", "allow-nether", true) if profile.family == "SPIGOT" => {
                Binding::Yaml("bukkit.yml", "settings.allow-nether")
            }
            ("serverProperties", "allow-nether", true) => {
                Binding::Yaml("config/paper-global.yml", "misc.enable-nether")
            }
            ("serverProperties", "spawn-monsters", true) => {
                Binding::Rule("minecraft:spawn_monsters")
            }
            ("serverProperties", "enable-command-block", true) => {
                Binding::Rule("minecraft:command_blocks_work")
            }
            ("serverProperties", "pvp", true) => Binding::Rule("minecraft:pvp"),
            ("gamerules", "advance_time", false) => Binding::Rule("doDaylightCycle"),
            ("gamerules", "spawn_mobs", false) => Binding::Rule("doMobSpawning"),
            ("gamerules", "command_block_output", false) => Binding::Rule("commandBlockOutput"),
            ("gamerules", "max_entity_cramming", false) => Binding::Rule("maxEntityCramming"),
            ("gamerules", "advance_time", _) => Binding::Rule("minecraft:advance_time"),
            ("gamerules", "spawn_mobs", _) => Binding::Rule("minecraft:spawn_mobs"),
            ("gamerules", "command_block_output", _) => {
                Binding::Rule("minecraft:command_block_output")
            }
            ("gamerules", "max_entity_cramming", _) => {
                Binding::Rule("minecraft:max_entity_cramming")
            }
            ("gamerules", _, _) => Binding::Rule("minecraft:allow_entering_nether_using_portals"),
            ("", "worldType", _) => Binding::WorldType,
            ("", "initialTime", _) => Binding::Time,
            _ => Binding::Properties,
        }
    }

    pub(super) fn gate(&self, profile: Profile, existing: bool) -> (&'static str, &'static str) {
        if existing && matches!(self.key, "worldType" | "level-seed" | "generate-structures") {
            return ("unsupported", "newWorldOnly");
        }
        let version = profile.version;
        let presence = match self.key {
            "simulation-distance" => since(version, [1, 17, 1], [1, 18, 2]),
            "require-resource-pack" | "resource-pack-prompt" => since(version, [1, 16, 5], [1, 17, 1]),
            "rate-limit" => since(version, [1, 16, 1], [1, 16, 2]),
            "entity-broadcast-range-percentage" | "enable-status" | "sync-chunk-writes" => {
                since(version, [1, 15, 2], [1, 16, 1])
            }
            "trident-despawn-rate" => since(version, [1, 14, 4], [1, 15, 2]),
            "function-permission-level" => since(version, [1, 14, 2], [1, 14, 4]),
            "enforce-whitelist" => since(version, [1, 12, 2], [1, 13, 0]),
            "max_entity_cramming" => since(version, [1, 8, 8], [1, 12, 2]),
            "resource-pack-id" => since(version, [1, 19, 4], [1, 20, 6]),
            "spawn-animals" | "spawn-npcs" => until(version, [1, 20, 6], LAST_LEGACY),
            "allow_entering_nether_using_portals" if !profile.current_storage() => Presence::Absent,
            // Plain `DEFAULT`/`FLAT` up to 1.16.5, namespaced IDs from 1.20.6.
            "worldType" if !profile.namespaced_level_type() && version.at_least([1, 16, 5]) && version.parts != [1, 16, 5] => {
                Presence::Unknown
            }
            _ => Presence::Present,
        };
        match presence {
            Presence::Absent => return ("unsupported", "noFieldForVersion"),
            Presence::Unknown => return ("unverified", "versionUnverified"),
            Presence::Present => (),
        }
        if self.key == "sync-chunk-writes" && profile.family != "SPIGOT" {
            return ("unverified", "jvmFlagUnverified");
        }
        if (self.key.starts_with("resource-pack") || self.key == "require-resource-pack")
            && !profile.current_storage()
        {
            return ("unverified", "resourcePackGroup");
        }
        match self.binding(profile) {
            Binding::Yaml(_, _) if self.key == "allow-nether" => ("available", ""),
            Binding::Yaml("spigot.yml", _)
                if version.at_least([1, 14, 0]) && !version.at_least([1, 15, 0])
                    && matches!(self.key, "view-distance" | "trident-despawn-rate") =>
            {
                ("unverified", "overrideUnverified")
            }
            Binding::Yaml("spigot.yml", _)
                if profile.family != "SPIGOT"
                    && matches!(self.key, "view-distance" | "simulation-distance") =>
            {
                ("unverified", "effectiveDistance")
            }
            Binding::Yaml("spigot.yml", _) => ("available", ""),
            Binding::Yaml(_, _) => ("unverified", "yamlNotWired"),
            Binding::Rule(_) if !existing && world_live::first_ready::supports(&version.to_string(), self.section, self.key) => ("available", ""),
            Binding::Rule(_) => ("unverified", "ruleReadback"),
            Binding::Time if !existing => ("available", ""),
            Binding::Time => ("unverified", "timeReadback"),
            _ => ("available", ""),
        }
    }

    pub(super) fn describe(&self, profile: Option<Profile>, existing: bool) -> Value {
        let binding = profile.map(|profile| self.binding(profile));
        let (status, reason) = profile.map_or(
            ("unverified", "profileUnknown"),
            |profile| self.gate(profile, existing),
        );
        let (source_kind, source_key) = match binding {
            Some(Binding::Rule(key)) => ("rule", key),
            Some(Binding::Time) => ("time", ""),
            Some(_) => ("file", ""),
            None => ("", ""),
        };
        let source = match binding {
            Some(Binding::Properties) => format!("server.properties · {}", self.key),
            Some(Binding::Yaml("spigot.yml", key)) => {
                format!("spigot.yml · world-settings.default.{key}")
            }
            Some(Binding::Yaml(path, key)) => format!("{path} · {key}"),
            Some(Binding::Rule(key)) => format!("遊戲規則 · {key}"),
            Some(Binding::WorldType) => {
                "server.properties · level-type / generator-settings".into()
            }
            Some(Binding::Time) => "世界時間（獨立操作）".into(),
            None => String::new(),
        };
        let category = match binding {
            Some(Binding::Yaml("config/paper-global.yml", _)) => "Paper",
            Some(Binding::Yaml(_, _)) => "Spigot／Bukkit",
            Some(Binding::Rule(_)) => "遊戲規則",
            _ if self.section == "gamerules" => "遊戲規則",
            _ if self.section == "spigot" => "Spigot／Bukkit",
            _ if self.section.is_empty()
                || matches!(
                    self.key,
                    "level-seed" | "generate-structures" | "max-world-size" | "allow-nether"
                ) =>
            {
                "世界"
            }
            _ => "伺服器",
        };
        let (kind, min, max, choices) = match self.kind {
            Bool => ("boolean", None, None, &["true", "false"][..]),
            Integer(min, max) => ("integer", Some(min), Some(max), &[][..]),
            Text(max) => ("text", None, Some(max as i32), &[][..]),
            Choice(options) => ("choice", None, None, options),
        };
        let evidence = if status == "unsupported" {
            "unsupported"
        } else {
            "unverified"
        };
        json!({"key": self.id(), "label": self.label, "category": category, "source": source,
            "sourceKind": source_kind, "sourceKey": source_key, "reasonCode": reason,
            "kind": kind, "min": min, "max": max, "choices": choices, "common": self.common,
            "status": status, "evidence": evidence, "reason": reason_text(reason)})
    }

    pub(super) fn normalize(&self, value: &str, profile: Profile) -> Result<String> {
        let invalid = || format!("InvalidPolicyValue: {}", self.id());
        if value.chars().any(char::is_control) {
            return Err(invalid());
        }
        match self.kind {
            Bool if matches!(value, "true" | "false") => Ok(value.into()),
            Integer(min, max) => value
                .parse::<i32>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .map(|n| n.to_string())
                .ok_or_else(invalid),
            Text(max) if value.encode_utf16().count() <= max => Ok(value.into()),
            Choice(options) if options.contains(&value) => Ok(value.into()),
            Choice(options) if profile.numeric_choices() => value
                .parse::<usize>()
                .ok()
                .and_then(|index| options.get(index))
                .filter(|_| self.section == "serverProperties")
                .map(|value| (*value).into())
                .ok_or_else(invalid),
            _ => Err(invalid()),
        }
    }

    pub(super) fn encode(&self, value: &str, profile: Profile) -> String {
        if profile.numeric_choices()
            && matches!(self.key, "difficulty" | "gamemode")
        {
            let Choice(options) = self.kind else {
                unreachable!()
            };
            return options
                .iter()
                .position(|option| *option == value)
                .expect("validated choice")
                .to_string();
        }
        super::encode_property(value)
    }
}

#[cfg(test)]
mod yaml_version_tests {
    use super::*;

    #[test]
    fn every_blocked_field_reports_a_known_reason_code() {
        for (family, versions) in PROFILES {
            for version in *versions {
                let profile = Profile::resolve(family, version).unwrap();
                for field in FIELDS {
                    for existing in [false, true] {
                        let (status, code) = field.gate(profile, existing);
                        let text = reason_text(code);
                        assert_eq!(status == "available", code.is_empty(), "{family} {version} {}", field.id());
                        assert!(code.is_empty() || !text.is_empty(), "unknown reason code {code}");
                    }
                }
            }
        }
        assert!(!reason_text("profileUnknown").is_empty());
    }

    #[test]
    fn real_core_yaml_matrix_keeps_unsupported_and_inherited_values_closed() {
        for (family, version, key, status) in [
            ("SPIGOT", "1.8.8", "item-despawn-rate", "available"),
            ("SPIGOT", "1.8.8", "view-distance", "available"),
            ("SPIGOT", "1.8.8", "simulation-distance", "unsupported"),
            ("SPIGOT", "1.8.8", "trident-despawn-rate", "unsupported"),
            ("PAPER", "26.2", "item-despawn-rate", "available"),
            ("PAPER", "26.3", "item-despawn-rate", "available"),
            ("FOLIA", "26.1.2", "item-despawn-rate", "available"),
            ("PAPER", "26.3", "view-distance", "unverified"),
            ("FOLIA", "26.1.2", "simulation-distance", "unverified"),
            ("SPIGOT", "1.12.2", "item-despawn-rate", "available"),
            ("SPIGOT", "1.14", "view-distance", "unverified"),
            ("SPIGOT", "1.14", "trident-despawn-rate", "unsupported"),
            ("SPIGOT", "1.16.5", "item-despawn-rate", "available"),
            ("SPIGOT", "1.16.5", "trident-despawn-rate", "available"),
            ("PAPER", "1.14", "item-despawn-rate", "available"),
            ("PAPER", "1.14.4", "item-despawn-rate", "available"),
            ("PAPER", "1.14.4", "trident-despawn-rate", "unsupported"),
            ("PAPER", "1.14.4", "view-distance", "unverified"),
            ("PAPER", "1.20.6", "item-despawn-rate", "available"),
            ("PAPER", "1.20.6", "simulation-distance", "unverified"),
            ("PAPER", "1.21.8", "item-despawn-rate", "available"),
            ("PAPER", "26.1.2", "item-despawn-rate", "available"),
        ] {
            let profile = Profile::resolve(family, version).unwrap();
            let field = FIELDS
                .iter()
                .find(|field| field.section == "spigot" && field.key == key)
                .unwrap();
            for existing in [false, true] {
                assert_eq!(field.gate(profile, existing).0, status, "{family} {version} {key}");
            }
        }
    }

    // #166: every release from 1.8.8 resolves, not only the listed ones.
    #[test]
    fn any_release_of_a_known_family_resolves() {
        for (family, version) in [("SPIGOT", "26.3"), ("spigot", "1.16.3"), ("PAPER", "1.9.4"), ("FOLIA", "26.2"), ("PAPER", "1.21.8")] {
            let profile = Profile::resolve(family, version).unwrap();
            assert_eq!(profile.key(), format!("{}@{version}", family.to_ascii_uppercase()));
        }
        // Transitional 1.21 releases, too old, pre-releases and unknown families stay closed.
        for (family, version) in [("SPIGOT", "1.21.9"), ("SPIGOT", "1.21.11"), ("SPIGOT", "1.7.10"),
            ("PAPER", "26.3-pre1"), ("PAPER", "26"), ("PURPUR", "26.3"), ("PAPER", "1.20.6.1")] {
            assert!(Profile::resolve(family, version).is_err(), "{family} {version}");
        }
    }

    // Boundaries read from the Spigot server JARs 1.8.8 to 26.3 (#166). A version
    // between two checked cores is unverified rather than guessed.
    #[test]
    fn field_presence_follows_the_checked_spigot_jars() {
        for (version, key, status, reason) in [
            ("1.12.2", "function-permission-level", "unsupported", "noFieldForVersion"),
            ("1.14.3", "function-permission-level", "unverified", "versionUnverified"),
            ("1.14.4", "function-permission-level", "available", ""),
            ("1.12.2", "enforce-whitelist", "unsupported", "noFieldForVersion"),
            ("1.13", "enforce-whitelist", "available", ""),
            ("1.16.1", "rate-limit", "unsupported", "noFieldForVersion"),
            ("1.16.3", "rate-limit", "available", ""),
            ("1.17.1", "simulation-distance", "unsupported", "noFieldForVersion"),
            ("1.18.1", "simulation-distance", "unverified", "versionUnverified"),
            ("1.18.2", "simulation-distance", "available", ""),
            ("26.3", "simulation-distance", "available", ""),
            ("1.20.6", "spawn-animals", "available", ""),
            ("1.21.4", "spawn-animals", "unverified", "versionUnverified"),
            ("1.21.8", "spawn-animals", "unsupported", "noFieldForVersion"),
            ("26.3", "spawn-animals", "unsupported", "noFieldForVersion"),
            ("1.8.8", "max_entity_cramming", "unsupported", "noFieldForVersion"),
            ("1.10.2", "max_entity_cramming", "unverified", "versionUnverified"),
            ("1.18.2", "worldType", "unverified", "versionUnverified"),
            ("1.16.5", "worldType", "available", ""),
            ("26.3", "allow-nether", "available", ""),
        ] {
            let profile = Profile::resolve("SPIGOT", version).unwrap();
            let field = FIELDS.iter().find(|field| field.key == key && field.section != "spigot").unwrap();
            assert_eq!(field.gate(profile, false), (status, reason), "{version} {key}");
        }
        assert!(Profile::resolve("SPIGOT", "1.13.2").unwrap().numeric_choices());
        assert!(!Profile::resolve("SPIGOT", "1.14").unwrap().numeric_choices());
    }
}
