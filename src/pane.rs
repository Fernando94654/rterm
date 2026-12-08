use crate::config::{expand_home, RunMode};
use crate::split::PANE_CLASS;
use crate::theme;
use crate::window::Win;
use gtk::{gio, glib, pango, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use vte4::{prelude::*, Terminal};

#[derive(Default, Clone)]
pub struct PaneOpts {
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub commands: Vec<String>,
    pub run: RunMode,
    pub delay_ms: u64,
    pub color: Option<String>,
    pub theme: Option<String>,
    // Open the pane without typing its commands (setup edit mode).
    pub skip_commands: bool,
}

#[derive(Clone, Default)]
pub struct PaneInfo {
    pub pid: Option<i32>,
    pub opts: PaneOpts,
}

// Set when rterm chose GSK_RENDERER itself, so child shells don't inherit it.
pub static STRIP_RENDERER_ENV: AtomicBool = AtomicBool::new(false);

thread_local! {
    // Per-terminal data, keyed by the terminal's object address.
    static INFO: RefCell<HashMap<usize, PaneInfo>> = RefCell::new(HashMap::new());
}

fn key(t: &Terminal) -> usize {
    t.as_ptr() as usize
}

pub fn info(t: &Terminal) -> PaneInfo {
    INFO.with(|m| m.borrow().get(&key(t)).cloned().unwrap_or_default())
}

// Current working directory of the pane's shell.
pub fn cwd_of(t: &Terminal) -> Option<String> {
    let pid = info(t).pid?;
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?.to_str().map(String::from)
}

pub fn titlebar_of(t: &Terminal) -> Option<gtk::Label> {
    crate::split::pane_of(t)?.first_child()?.downcast().ok()
}

pub fn display_title(t: &Terminal) -> String {
    t.window_title()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Terminal".into())
}

pub fn create(win: &Rc<Win>, opts: PaneOpts) -> gtk::Box {
    let cfg = &win.cfg;
    let theme_name = opts.theme.clone().unwrap_or_else(|| cfg.theme.clone());
    let theme = cfg.theme(&theme_name);

    let term = Terminal::builder().hexpand(true).vexpand(true).build();
    term.set_font_desc(Some(&pango::FontDescription::from_string(&cfg.font())));
    vte4::TerminalExt::set_font_options(&term, Some(&theme::font_options()));
    term.set_scrollback_lines(cfg.scrollback);
    term.set_audible_bell(cfg.audible_bell);
    term.set_allow_hyperlink(false);
    term.set_mouse_autohide(true);
    term.set_cursor_blink_mode(if cfg.cursor_blink { vte4::CursorBlinkMode::On } else { vte4::CursorBlinkMode::Off });
    theme::apply(&term, &theme, opts.color.as_deref());

    let pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
    pane.add_css_class(PANE_CLASS);
    pane.set_hexpand(true);
    pane.set_vexpand(true);

    let titlebar = gtk::Label::builder()
        .label(opts.title.as_deref().unwrap_or("Terminal"))
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .visible(cfg.titlebar)
        .build();
    titlebar.add_css_class("rterm-titlebar");
    if opts.title.is_some() {
        titlebar.add_css_class("fixed-title");
    }
    if let Some(c) = &opts.color {
        titlebar.add_css_class(&theme::pane_color_class(c));
    }
    pane.append(&titlebar);

    match theme::background_texture(&theme) {
        Some(tex) => {
            let pic = gtk::Picture::for_paintable(&tex);
            pic.set_content_fit(gtk::ContentFit::Cover);
            pic.set_can_shrink(true);
            let overlay = gtk::Overlay::builder().child(&pic).hexpand(true).vexpand(true).build();
            overlay.add_overlay(&term);
            overlay.set_measure_overlay(&term, true);
            pane.append(&overlay);
        }
        None => pane.append(&term),
    }

    INFO.with(|m| {
        m.borrow_mut().insert(key(&term), PaneInfo { pid: None, opts: opts.clone() })
    });
    term.connect_destroy(|t| {
        INFO.with(|m| m.borrow_mut().remove(&key(t)));
    });

    let focus = gtk::EventControllerFocus::new();
    let w = Rc::downgrade(win);
    let t = term.downgrade();
    focus.connect_enter(move |_| {
        if let (Some(win), Some(t)) = (w.upgrade(), t.upgrade()) {
            if let Some(tb) = titlebar_of(&t) {
                tb.add_css_class("focused");
            }
            win.on_focus(&t);
        }
    });
    let t = term.downgrade();
    focus.connect_leave(move |_| {
        if let Some(tb) = t.upgrade().and_then(|t| titlebar_of(&t)) {
            tb.remove_css_class("focused");
        }
    });
    term.add_controller(focus);

    let w = Rc::downgrade(win);
    term.connect_window_title_changed(move |t| {
        if let Some(tb) = titlebar_of(t)
            && !tb.has_css_class("fixed-title") {
                tb.set_label(&display_title(t));
            }
        if let Some(win) = w.upgrade()
            && t.has_focus() {
                win.on_focus(t);
            }
    });

    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    click.connect_pressed(|g, _, x, y| {
        if let Some(t) = g.widget().and_then(|w| w.downcast::<Terminal>().ok()) {
            t.grab_focus();
            show_menu(&t, x, y);
            g.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    term.add_controller(click);

    let w = Rc::downgrade(win);
    term.connect_child_exited(move |t, _status| {
        if let Some(win) = w.upgrade() {
            win.close_terminal(t);
        }
    });

    spawn(&term, &cfg.shell(), opts);
    pane
}

fn spawn(term: &Terminal, shell: &str, opts: PaneOpts) {
    let cwd = opts
        .cwd
        .as_deref()
        .map(expand_home)
        .filter(|p| p.is_dir())
        .or_else(dirs::home_dir)
        .and_then(|p| p.to_str().map(String::from));
    let argv: Vec<&str> = if STRIP_RENDERER_ENV.load(Ordering::Relaxed) {
        vec!["/usr/bin/env", "-u", "GSK_RENDERER", shell]
    } else {
        vec![shell]
    };
    let t = term.downgrade();
    term.spawn_async(
        vte4::PtyFlags::DEFAULT,
        cwd.as_deref(),
        &argv,
        &["TERM_PROGRAM=rterm"],
        glib::SpawnFlags::DEFAULT,
        || {},
        -1,
        None::<&gio::Cancellable>,
        move |res| {
            let Some(t) = t.upgrade() else { return };
            match res {
                Ok(pid) => {
                    INFO.with(|m| {
                        if let Some(i) = m.borrow_mut().get_mut(&key(&t)) {
                            i.pid = Some(pid.0);
                        }
                    });
                    if !opts.skip_commands {
                        feed_commands(&t, &opts.commands, opts.run, opts.delay_ms);
                    }
                }
                Err(e) => t.feed(format!("rterm: failed to start shell: {e}\r\n").as_bytes()),
            }
        },
    );
}

// Applies edited pane options: title, color and stored commands.
pub fn update(win: &Win, term: &Terminal, opts: PaneOpts) {
    let theme_name = opts.theme.clone().unwrap_or_else(|| win.cfg.theme.clone());
    theme::apply(term, &win.cfg.theme(&theme_name), opts.color.as_deref());
    if let Some(tb) = titlebar_of(term) {
        for c in tb.css_classes() {
            if c.starts_with("pc-") {
                tb.remove_css_class(&c);
            }
        }
        if let Some(c) = &opts.color {
            tb.add_css_class(&theme::pane_color_class(c));
        }
        match &opts.title {
            Some(t) => {
                tb.add_css_class("fixed-title");
                tb.set_label(t);
            }
            None => {
                tb.remove_css_class("fixed-title");
                tb.set_label(&display_title(term));
            }
        }
    }
    INFO.with(|m| {
        if let Some(i) = m.borrow_mut().get_mut(&key(term)) {
            i.opts = opts;
        }
    });
}

pub fn run_commands(term: &Terminal, opts: &PaneOpts) {
    feed_commands(term, &opts.commands, opts.run, opts.delay_ms);
}

fn show_menu(term: &Terminal, x: f64, y: f64) {
    let menu = gio::Menu::new();
    let section = |items: &[(&str, &str)]| {
        let s = gio::Menu::new();
        for (label, action) in items {
            s.append(Some(label), Some(&format!("win.{}", crate::keys::action_name(action))));
        }
        menu.append_section(None, &s);
    };
    section(&[("Copy", "copy"), ("Paste", "paste")]);
    section(&[("Split top/bottom", "split_horizontal"), ("Split side by side", "split_vertical"), ("New tab", "new_tab")]);
    section(&[("Edit pane…", "edit_pane"), ("Save layout as setup…", "save_setup"), ("Open / manage setups…", "open_setup_picker")]);
    section(&[("Close pane", "close_pane")]);
    let pop = gtk::PopoverMenu::from_model(Some(&menu));
    pop.set_parent(term);
    pop.set_has_arrow(false);
    pop.set_halign(gtk::Align::Start);
    pop.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}

// Types the commands into the shell; in wait mode the last one is left for Enter.
fn feed_commands(term: &Terminal, cmds: &[String], run: RunMode, delay_ms: u64) {
    let n = cmds.len();
    let lines: Vec<Vec<u8>> = cmds
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut b = c.clone().into_bytes();
            if !(run == RunMode::Wait && i + 1 == n) {
                b.push(b'\n');
            }
            b
        })
        .collect();
    if delay_ms == 0 {
        lines.iter().for_each(|l| term.feed_child(l));
        return;
    }
    feed_step(term.downgrade(), Rc::new(lines), 0, delay_ms);
}

fn feed_step(t: glib::WeakRef<Terminal>, lines: Rc<Vec<Vec<u8>>>, i: usize, delay_ms: u64) {
    let Some(term) = t.upgrade() else { return };
    let Some(line) = lines.get(i) else { return };
    term.feed_child(line);
    if i + 1 < lines.len() {
        glib::timeout_add_local_once(std::time::Duration::from_millis(delay_ms), move || {
            feed_step(t, lines, i + 1, delay_ms)
        });
    }
}
