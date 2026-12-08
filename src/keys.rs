use crate::config::Config;
use gtk::gdk::{Key, ModifierType};

// (config name, default accelerators separated by spaces); defaults follow Terminator.
pub const ACTIONS: &[(&str, &str)] = &[
    ("split_horizontal", "<Ctrl><Shift>o"),
    ("split_vertical", "<Ctrl><Shift>e"),
    ("close_pane", "<Ctrl><Shift>w"),
    ("new_tab", "<Ctrl><Shift>t"),
    ("new_window", "<Ctrl><Shift>i"),
    ("close_window", "<Ctrl><Shift>q"),
    ("next_tab", "<Ctrl>Page_Down"),
    ("prev_tab", "<Ctrl>Page_Up"),
    ("focus_up", "<Alt>Up"),
    ("focus_down", "<Alt>Down"),
    ("focus_left", "<Alt>Left"),
    ("focus_right", "<Alt>Right"),
    ("next_pane", "<Ctrl><Shift>n <Ctrl>Tab"),
    ("prev_pane", "<Ctrl><Shift>p <Ctrl><Shift>ISO_Left_Tab"),
    ("zoom_pane", "<Ctrl><Shift>x"),
    ("resize_up", "<Ctrl><Shift>Up"),
    ("resize_down", "<Ctrl><Shift>Down"),
    ("resize_left", "<Ctrl><Shift>Left"),
    ("resize_right", "<Ctrl><Shift>Right"),
    ("copy", "<Ctrl><Shift>c"),
    ("paste", "<Ctrl><Shift>v"),
    ("font_bigger", "<Ctrl>plus <Ctrl>equal <Ctrl>KP_Add"),
    ("font_smaller", "<Ctrl>minus <Ctrl>KP_Subtract"),
    ("font_reset", "<Ctrl>0"),
    ("open_setup_picker", "<Ctrl><Shift>l"),
    ("edit_pane", ""),
    ("save_setup", ""),
];

pub fn action_name(key: &str) -> String {
    key.replace('_', "-")
}

const MODS: ModifierType = ModifierType::CONTROL_MASK
    .union(ModifierType::SHIFT_MASK)
    .union(ModifierType::ALT_MASK)
    .union(ModifierType::SUPER_MASK);

pub struct Binding {
    key: Key,
    mods: ModifierType,
    pub action: &'static str,
}

// Parses accelerators like "<Ctrl><Shift>o" or "<Alt>Left".
pub fn parse_accel(accel: &str) -> Option<(Key, ModifierType)> {
    let mut mods = ModifierType::empty();
    let mut rest = accel.trim();
    while let Some(r) = rest.strip_prefix('<') {
        let end = r.find('>')?;
        mods |= match r[..end].to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "primary" => ModifierType::CONTROL_MASK,
            "shift" => ModifierType::SHIFT_MASK,
            "alt" | "mod1" => ModifierType::ALT_MASK,
            "super" => ModifierType::SUPER_MASK,
            _ => return None,
        };
        rest = &r[end + 1..];
    }
    let key = Key::from_name(rest)?;
    Some((key.to_lower(), mods))
}

// Parses the configured accelerators; returns the bindings and any config errors.
pub fn bindings(cfg: &Config) -> (Vec<Binding>, Vec<String>) {
    let mut errs = Vec::new();
    for k in cfg.keys.keys() {
        if !ACTIONS.iter().any(|(n, _)| n == k) {
            errs.push(format!("[keys]: unknown action '{k}'"));
        }
    }
    let mut out = Vec::new();
    for (name, default) in ACTIONS {
        let value = cfg.keys.get(*name).map(String::as_str).unwrap_or(default);
        for a in value.split_whitespace() {
            match parse_accel(a) {
                Some((key, mods)) => out.push(Binding { key, mods, action: name }),
                None => errs.push(format!("[keys] {name}: invalid accelerator '{a}'")),
            }
        }
    }
    (out, errs)
}

// Finds the action for a key press; Shift is ignored for symbols like "plus" that need it.
pub fn lookup(bindings: &[Binding], key: Key, state: ModifierType) -> Option<&'static str> {
    let key = key.to_lower();
    let state = state & MODS;
    let no_shift = state - ModifierType::SHIFT_MASK;
    let exact = bindings.iter().find(|b| b.key == key && b.mods == state);
    exact
        .or_else(|| {
            let is_letter = key.to_unicode().is_some_and(|c| c.is_alphabetic());
            (!is_letter && state.contains(ModifierType::SHIFT_MASK))
                .then(|| bindings.iter().find(|b| b.key == key && b.mods == no_shift))
                .flatten()
        })
        .map(|b| b.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_bindings() -> Vec<Binding> {
        let (b, errs) = bindings(&Config::default());
        assert!(errs.is_empty(), "{errs:?}");
        b
    }

    #[test]
    fn ctrl_shift_letter_matches_uppercase_event() {
        let b = cfg_bindings();
        let st = ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK;
        assert_eq!(lookup(&b, Key::O, st), Some("split_horizontal"));
        assert_eq!(lookup(&b, Key::E, st), Some("split_vertical"));
        assert_eq!(lookup(&b, Key::W, st), Some("close_pane"));
        assert_eq!(lookup(&b, Key::L, st), Some("open_setup_picker"));
    }

    #[test]
    fn alt_arrows_and_ignored_mods() {
        let b = cfg_bindings();
        let st = ModifierType::ALT_MASK | ModifierType::LOCK_MASK;
        assert_eq!(lookup(&b, Key::Left, st), Some("focus_left"));
        assert_eq!(lookup(&b, Key::Page_Down, ModifierType::CONTROL_MASK), Some("next_tab"));
    }

    #[test]
    fn plain_keys_pass_through() {
        let b = cfg_bindings();
        assert_eq!(lookup(&b, Key::o, ModifierType::empty()), None);
        assert_eq!(lookup(&b, Key::c, ModifierType::CONTROL_MASK), None);
        assert_eq!(lookup(&b, Key::O, ModifierType::SHIFT_MASK), None);
    }

    #[test]
    fn shifted_symbol() {
        let b = cfg_bindings();
        let st = ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK;
        assert_eq!(lookup(&b, Key::plus, st), Some("font_bigger"));
    }
}
