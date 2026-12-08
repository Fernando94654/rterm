use crate::config::{expand_home, Config, Theme};
use gtk::gdk;
use vte4::TerminalExtManual;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

thread_local! {
    static CSS: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static BASE: RefCell<String> = const { RefCell::new(String::new()) };
    static PANE_COLORS: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    static TEXTURES: RefCell<HashMap<String, gdk::Texture>> = RefCell::new(HashMap::new());
}

// (Re)builds the app-wide stylesheet from the config.
pub fn install_css(cfg: &Config) {
    let base = format!(
        ".rterm-window, .rterm-window notebook, .rterm-window notebook > stack {{ background-color: transparent; }}\n\
         .rterm-titlebar {{ padding: 1px 6px; font-size: 9pt; background-color: {bg}; color: #e0e0e0; }}\n\
         .rterm-titlebar.focused {{ background-color: {focus}; color: #ffffff; font-weight: bold; }}\n\
         .rterm-picker row {{ padding: 6px 10px; }}\n",
        bg = cfg.titlebar_color,
        focus = cfg.titlebar_focused,
    );
    BASE.with(|b| *b.borrow_mut() = base);
    reload();
}

fn reload() {
    let Some(display) = gdk::Display::default() else { return };
    let mut css = BASE.with(|b| b.borrow().clone());
    PANE_COLORS.with(|set| {
        for c in set.borrow().iter() {
            let id = &c[1..];
            css.push_str(&format!(
                ".rterm-titlebar.pc-{id} {{ background-color: {c}; }}\n\
                 .rterm-titlebar.pc-{id}.focused {{ box-shadow: inset 0 -3px #ffffff; }}\n"
            ));
        }
    });
    CSS.with(|p| {
        let mut p = p.borrow_mut();
        let provider = p.get_or_insert_with(|| {
            let prov = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(&display, &prov, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            prov
        });
        provider.load_from_string(&css);
    });
}

// Returns the CSS class for a validated #rrggbb pane color.
pub fn pane_color_class(color: &str) -> String {
    let c = color.to_ascii_lowercase();
    let added = PANE_COLORS.with(|s| s.borrow_mut().insert(c.clone()));
    if added {
        reload();
    }
    format!("pc-{}", &c[1..])
}

fn rgba(s: &str) -> gdk::RGBA {
    gdk::RGBA::parse(s).unwrap_or(gdk::RGBA::BLACK)
}

pub fn apply(term: &vte4::Terminal, theme: &Theme, tint: Option<&str>) {
    let fg = rgba(&theme.foreground);
    let mut bg = rgba(tint.unwrap_or(&theme.background));
    bg.set_alpha(theme.opacity as f32);
    let palette: Vec<gdk::RGBA> = theme.palette.iter().map(|c| rgba(c)).collect();
    let refs: Vec<&gdk::RGBA> = palette.iter().collect();
    term.set_colors(Some(&fg), Some(&bg), &refs);
}

// Loads a background image once and shares it between all panes.
pub fn background_texture(theme: &Theme) -> Option<gdk::Texture> {
    let path = theme.background_image.as_deref().filter(|p| !p.is_empty())?;
    TEXTURES.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(tex) = t.get(path) {
            return Some(tex.clone());
        }
        match gdk::Texture::from_filename(expand_home(path)) {
            Ok(tex) => {
                t.insert(path.to_string(), tex.clone());
                Some(tex)
            }
            Err(e) => {
                eprintln!("rterm: cannot load background image {path}: {e}");
                None
            }
        }
    })
}

const DESKTOP_SCHEMA: &str = "org.gnome.desktop.interface";

fn desktop_settings() -> Option<gtk::gio::Settings> {
    let source = gtk::gio::SettingsSchemaSource::default()?;
    let schema = source.lookup(DESKTOP_SCHEMA, true)?;
    Some(gtk::gio::Settings::new_full(&schema, None::<&gtk::gio::SettingsBackend>, None))
}

// Reads a string key from the GNOME desktop interface settings.
pub fn system_setting(key: &str) -> Option<String> {
    use gtk::gio::prelude::SettingsExt;
    let s = desktop_settings()?;
    s.settings_schema()?.has_key(key).then(|| s.string(key).to_string())
}

// Font hinting and antialiasing matching the desktop settings.
pub fn font_options() -> gtk::cairo::FontOptions {
    use gtk::cairo::{Antialias, HintMetrics, HintStyle};
    let mut opts = gtk::cairo::FontOptions::new().expect("cairo font options");
    opts.set_hint_style(match system_setting("font-hinting").as_deref() {
        Some("none") => HintStyle::None,
        Some("medium") => HintStyle::Medium,
        Some("full") => HintStyle::Full,
        _ => HintStyle::Slight,
    });
    opts.set_antialias(match system_setting("font-antialiasing").as_deref() {
        Some("none") => Antialias::None,
        Some("rgba") => Antialias::Subpixel,
        _ => Antialias::Gray,
    });
    opts.set_hint_metrics(HintMetrics::On);
    opts
}
