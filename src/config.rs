use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

const MAX_FILE_SIZE: u64 = 1024 * 1024;

pub fn config_dir() -> PathBuf {
    CONFIG_DIR.get().cloned().unwrap_or_else(|| {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(".config"))
            .join("rterm")
    })
}

fn setups_dir() -> PathBuf {
    config_dir().join("setups")
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub font: String,
    pub scrollback: i64,
    pub theme: String,
    pub shell: Option<String>,
    pub renderer: String,
    pub titlebar: bool,
    pub titlebar_color: String,
    pub titlebar_focused: String,
    pub cursor_blink: bool,
    pub audible_bell: bool,
    pub themes: HashMap<String, Theme>,
    pub keys: HashMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font: "system".into(),
            scrollback: 10000,
            theme: "dark".into(),
            shell: None,
            renderer: "cairo".into(),
            titlebar: true,
            titlebar_color: "#3a3a3a".into(),
            titlebar_focused: "#c01c28".into(),
            cursor_blink: false,
            audible_bell: false,
            themes: HashMap::new(),
            keys: HashMap::new(),
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub foreground: String,
    pub background: String,
    pub opacity: f64,
    pub background_image: Option<String>,
    pub palette: Vec<String>,
}

const TANGO: [&str; 16] = [
    "#2e3436", "#cc0000", "#4e9a06", "#c4a000", "#3465a4", "#75507b", "#06989a", "#d3d7cf",
    "#555753", "#ef2929", "#8ae234", "#fce94f", "#729fcf", "#ad7fa8", "#34e2e2", "#eeeeec",
];

const SOLARIZED: [&str; 16] = [
    "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5",
    "#002b36", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
];

impl Default for Theme {
    fn default() -> Self {
        Self {
            foreground: "#d0d0d0".into(),
            background: "#000000".into(),
            opacity: 1.0,
            background_image: None,
            palette: TANGO.iter().map(|s| s.to_string()).collect(),
        }
    }
}

fn builtin_theme(name: &str) -> Option<Theme> {
    let t = Theme::default();
    match name {
        "dark" => Some(t),
        "light" => Some(Theme { foreground: "#2e3436".into(), background: "#fafafa".into(), ..t }),
        "solarized-dark" => Some(Theme {
            foreground: "#839496".into(),
            background: "#002b36".into(),
            palette: SOLARIZED.iter().map(|s| s.to_string()).collect(),
            ..t
        }),
        _ => None,
    }
}

impl Config {
    pub fn theme(&self, name: &str) -> Theme {
        self.themes
            .get(name)
            .cloned()
            .or_else(|| builtin_theme(name))
            .or_else(|| self.themes.get(&self.theme).cloned())
            .or_else(|| builtin_theme(&self.theme))
            .unwrap_or_default()
    }

    // Resolves "system" to the desktop's monospace font.
    pub fn font(&self) -> String {
        if self.font != "system" {
            return self.font.clone();
        }
        crate::theme::system_setting("monospace-font-name")
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "Monospace 11".into())
    }

    pub fn shell(&self) -> String {
        self.shell
            .clone()
            .or_else(|| std::env::var("SHELL").ok())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/bash".into())
    }

    fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        for c in [&self.titlebar_color, &self.titlebar_focused] {
            if !is_hex_color(c) {
                errs.push(format!("invalid color '{c}' (use #rrggbb)"));
            }
        }
        for (name, t) in &self.themes {
            errs.extend(t.validate().into_iter().map(|e| format!("theme '{name}': {e}")));
        }
        errs
    }
}

impl Theme {
    fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        for c in std::iter::once(&self.foreground)
            .chain(std::iter::once(&self.background))
            .chain(self.palette.iter())
        {
            if !is_hex_color(c) {
                errs.push(format!("invalid color '{c}' (use #rrggbb)"));
            }
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            errs.push("opacity must be between 0.0 and 1.0".into());
        }
        if !self.palette.is_empty() && self.palette.len() != 8 && self.palette.len() != 16 {
            errs.push("palette must have 8 or 16 colors".into());
        }
        errs
    }
}

pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn expand_home(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None if p == "~" => dirs::home_dir().unwrap_or_default(),
        None => PathBuf::from(p),
    }
}

// Refuse files or directories that someone else could have modified.
fn check_owner_perms(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let me = fs::metadata("/proc/self").map(|m| m.uid()).map_err(|e| e.to_string())?;
    if meta.uid() != me {
        return Err(format!("{} is not owned by you; refusing to load it", path.display()));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!(
            "{} is writable by group/others; run `chmod go-w {}`",
            path.display(),
            path.display()
        ));
    }
    Ok(())
}

fn read_secure(path: &Path) -> Result<String, String> {
    if let Some(parent) = path.parent() {
        check_owner_perms(parent)?;
    }
    check_owner_perms(path)?;
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_FILE_SIZE {
        return Err(format!("{} is not a regular file under 1 MiB", path.display()));
    }
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

// Returns the config (defaults on error) plus any error messages to show.
pub fn load() -> (Config, Vec<String>) {
    let path = config_dir().join("config.toml");
    if !path.exists() {
        return (Config::default(), Vec::new());
    }
    let text = match read_secure(&path) {
        Ok(t) => t,
        Err(e) => return (Config::default(), vec![e]),
    };
    match toml::from_str::<Config>(&text) {
        Ok(cfg) => {
            let errs: Vec<String> = cfg.validate().into_iter().map(|e| format!("config.toml: {e}")).collect();
            if errs.is_empty() { (cfg, errs) } else { (Config::default(), errs) }
        }
        Err(e) => (Config::default(), vec![format!("config.toml: {e}")]),
    }
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    #[serde(default, skip_serializing)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    pub tabs: Vec<TabDef>,
    #[serde(default)]
    pub panes: BTreeMap<String, PaneDef>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TabDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub layout: Layout,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Layout {
    Split { split: SplitDir, children: Vec<Layout> },
    Pane { pane: String },
}

// Terminator semantics: horizontal = panes stacked top/bottom, vertical = side by side.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SplitDir {
    Horizontal,
    Vertical,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum RunMode {
    #[default]
    Auto,
    Wait,
}

impl RunMode {
    fn is_auto(&self) -> bool {
        *self == RunMode::Auto
    }
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PaneDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    #[serde(skip_serializing_if = "RunMode::is_auto")]
    pub run: RunMode,
    #[serde(skip_serializing_if = "is_zero")]
    pub delay_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
}

pub fn valid_setup_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Setup {
    pub fn validate(&self) -> Result<(), String> {
        if self.tabs.is_empty() {
            return Err("setup has no [[tabs]]".into());
        }
        fn walk(l: &Layout) -> Result<(), String> {
            match l {
                Layout::Pane { .. } => Ok(()),
                Layout::Split { children, .. } if children.is_empty() => {
                    Err("a split needs at least one child".into())
                }
                Layout::Split { children, .. } => children.iter().try_for_each(walk),
            }
        }
        for t in &self.tabs {
            walk(&t.layout)?;
        }
        for (name, p) in &self.panes {
            if let Some(c) = &p.color
                && !is_hex_color(c) {
                    return Err(format!("pane '{name}': invalid color '{c}' (use #rrggbb)"));
                }
            if p.delay_ms > 60_000 {
                return Err(format!("pane '{name}': delay_ms must be <= 60000"));
            }
            for cmd in &p.commands {
                if cmd.chars().any(|c| c.is_control() && c != '\t') {
                    return Err(format!("pane '{name}': commands must not contain control characters"));
                }
            }
        }
        Ok(())
    }
}

pub fn load_setup(name: &str) -> Result<Setup, String> {
    if !valid_setup_name(name) {
        return Err(format!("invalid setup name '{name}' (use letters, digits, - and _)"));
    }
    let path = setups_dir().join(format!("{name}.toml"));
    if !path.exists() {
        return Err(format!("setup '{name}' not found at {}", path.display()));
    }
    let text = read_secure(&path)?;
    let mut setup: Setup = toml::from_str(&text).map_err(|e| format!("{name}.toml: {e}"))?;
    if setup.name.is_empty() {
        setup.name = name.to_string();
    }
    setup.validate().map_err(|e| format!("{name}.toml: {e}"))?;
    Ok(setup)
}

// Lists (file name, description) for every setup file.
pub fn list_setups() -> Vec<(String, String)> {
    let Ok(entries) = fs::read_dir(setups_dir()) else { return Vec::new() };
    let mut out: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension()? != "toml" {
                return None;
            }
            let name = p.file_stem()?.to_str()?.to_string();
            if !valid_setup_name(&name) {
                return None;
            }
            let desc = load_setup(&name).map(|s| s.description).unwrap_or_else(|e| format!("error: {e}"));
            Some((name, desc))
        })
        .collect();
    out.sort();
    out
}

fn setup_path(name: &str) -> Result<PathBuf, String> {
    if !valid_setup_name(name) {
        return Err(format!("invalid setup name '{name}' (use letters, digits, - and _)"));
    }
    Ok(setups_dir().join(format!("{name}.toml")))
}

pub fn setup_exists(name: &str) -> bool {
    setup_path(name).is_ok_and(|p| p.exists())
}

// Writes a setup atomically with owner-only permissions, then checks it loads back.
pub fn save_setup(name: &str, setup: &Setup) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let path = setup_path(name)?;
    setup.validate()?;
    let text = toml::to_string_pretty(setup).map_err(|e| e.to_string())?;
    let dir = setups_dir();
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{name}.toml.tmp"));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(format!("# rterm setup, saved from the UI\n{text}").as_bytes()).map_err(|e| e.to_string())?;
    drop(f);
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    load_setup(name).map(|_| ())
}

pub fn rename_setup(old: &str, new: &str) -> Result<(), String> {
    let (from, to) = (setup_path(old)?, setup_path(new)?);
    if to.exists() {
        return Err(format!("a setup named '{new}' already exists"));
    }
    fs::rename(from, to).map_err(|e| e.to_string())
}

pub fn delete_setup(name: &str) -> Result<(), String> {
    fs::remove_file(setup_path(name)?).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_round_trip() {
        let dir = std::env::temp_dir().join(format!("rterm-test-{}", std::process::id()));
        let _ = CONFIG_DIR.set(dir.clone());
        let mut panes = BTreeMap::new();
        panes.insert(
            "p1".to_string(),
            PaneDef {
                title: Some("robot".into()),
                commands: vec!["ssh frida".into(), "ros2 topic list".into()],
                run: RunMode::Wait,
                delay_ms: 500,
                color: Some("#5a1e1e".into()),
                ..Default::default()
            },
        );
        panes.insert("p2".to_string(), PaneDef { cwd: Some("/tmp".into()), ..Default::default() });
        let setup = Setup {
            name: "rt".into(),
            description: "round trip".into(),
            theme: None,
            tabs: vec![
                TabDef {
                    title: Some("main".into()),
                    layout: Layout::Split {
                        split: SplitDir::Vertical,
                        children: vec![
                            Layout::Pane { pane: "p1".into() },
                            Layout::Split {
                                split: SplitDir::Horizontal,
                                children: vec![Layout::Pane { pane: "p2".into() }, Layout::Pane { pane: "p3".into() }],
                            },
                        ],
                    },
                },
                TabDef { title: None, layout: Layout::Pane { pane: "p2".into() } },
            ],
            panes,
        };
        save_setup("rt", &setup).unwrap();
        assert_eq!(load_setup("rt").unwrap(), setup);
        rename_setup("rt", "rt2").unwrap();
        assert!(!setup_exists("rt") && setup_exists("rt2"));
        delete_setup("rt2").unwrap();
        assert!(save_setup("../evil", &setup).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
