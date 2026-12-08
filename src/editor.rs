use crate::config::{self, is_hex_color, Layout, PaneDef, RunMode, Setup, SplitDir, TabDef};
use crate::pane::{self, PaneOpts};
use crate::split::{self, PANE_CLASS};
use crate::window::{show_errors, Win};
use gtk::{gdk, gio, glib, prelude::*};
use std::collections::BTreeMap;
use std::rc::Rc;
use vte4::Terminal;

// Modal dialog with a content grid and Cancel/primary buttons; returns (dialog, grid, primary button).
pub fn dialog(parent: &impl IsA<gtk::Window>, title: &str, primary: &str) -> (gtk::Window, gtk::Grid, gtk::Button) {
    let d = gtk::Window::builder().title(title).modal(true).transient_for(parent).resizable(true).build();
    let grid = gtk::Grid::builder().row_spacing(8).column_spacing(10).build();
    let cancel = gtk::Button::with_label("Cancel");
    let ok = gtk::Button::with_label(primary);
    ok.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&ok);
    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 12);
    vbox.set_margin_top(14);
    vbox.set_margin_bottom(14);
    vbox.set_margin_start(14);
    vbox.set_margin_end(14);
    vbox.append(&grid);
    vbox.append(&buttons);
    d.set_child(Some(&vbox));
    d.set_default_widget(Some(&ok));
    let dd = d.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(d) = dd.upgrade() {
            d.close();
        }
    });
    let esc = gtk::EventControllerKey::new();
    let dd = d.downgrade();
    esc.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape
            && let Some(d) = dd.upgrade()
        {
            d.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    d.add_controller(esc);
    (d, grid, ok)
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(1.0).valign(gtk::Align::Start).build()
}

fn hint(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).build();
    l.add_css_class("dim-label");
    l
}

fn nonempty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

fn rgba_to_hex(c: &gdk::RGBA) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.red()), b(c.green()), b(c.blue()))
}

pub fn edit_pane(win: &Rc<Win>, term: &Terminal) {
    let cur = pane::info(term).opts;
    let (d, grid, ok) = dialog(&win.window, "Edit pane", "Apply");
    d.set_default_width(560);

    let title = gtk::Entry::builder().text(cur.title.clone().unwrap_or_default()).placeholder_text("Shown in the pane's title bar").hexpand(true).build();
    let cwd_default = cur.cwd.clone().or_else(|| pane::cwd_of(term)).unwrap_or_default();
    let cwd = gtk::Entry::builder().text(cwd_default).placeholder_text("~/frida_ws").build();
    let buffer = gtk::TextBuffer::new(None);
    buffer.set_text(&cur.commands.join("\n"));
    let commands = gtk::TextView::builder().buffer(&buffer).monospace(true).top_margin(6).bottom_margin(6).left_margin(6).build();
    let scroller = gtk::ScrolledWindow::builder().child(&commands).min_content_height(130).hexpand(true).build();
    scroller.add_css_class("frame");
    let run = gtk::DropDown::from_strings(&["Run all commands automatically", "Type the last command and wait for Enter"]);
    run.set_selected(if cur.run == RunMode::Wait { 1 } else { 0 });
    let delay = gtk::SpinButton::with_range(0.0, 60000.0, 100.0);
    delay.set_value(cur.delay_ms as f64);
    let use_color = gtk::CheckButton::with_label("Tint this pane");
    use_color.set_active(cur.color.is_some());
    let color = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
    color.set_rgba(&gdk::RGBA::parse(cur.color.as_deref().unwrap_or("#5a1e1e")).unwrap_or(gdk::RGBA::BLACK));
    let color_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    color_row.append(&use_color);
    color_row.append(&color);
    let run_now = gtk::CheckButton::with_label("Run the commands in this pane now");

    let mut row = 0;
    let mut add = |name: &str, w: &gtk::Widget| {
        grid.attach(&label(name), 0, row, 1, 1);
        grid.attach(w, 1, row, 1, 1);
        row += 1;
    };
    add("Title", title.upcast_ref());
    add("Folder", cwd.upcast_ref());
    add("Commands", scroller.upcast_ref());
    add("", hint("One command per line. After \"ssh host\", the next lines run on the remote machine.").upcast_ref());
    add("When opened", run.upcast_ref());
    add("Delay (ms)", delay.upcast_ref());
    add("", hint("Pause between commands, e.g. 1000 to let ssh connect.").upcast_ref());
    add("Color", color_row.upcast_ref());
    add("", run_now.upcast_ref());

    let w = Rc::downgrade(win);
    let t = term.downgrade();
    let dd = d.downgrade();
    let first = title.clone();
    ok.connect_clicked(move |_| {
        let (Some(win), Some(term), Some(d)) = (w.upgrade(), t.upgrade(), dd.upgrade()) else { return };
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let cmds: Vec<String> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).map(String::from).collect();
        if cmds.iter().any(|c| c.chars().any(|ch| ch.is_control() && ch != '\t')) {
            return show_errors(&win.window, &["Commands must not contain control characters".into()]);
        }
        let col = use_color.is_active().then(|| rgba_to_hex(&color.rgba())).filter(|c| is_hex_color(c));
        let opts = PaneOpts {
            title: nonempty(&title.text()),
            cwd: nonempty(&cwd.text()),
            commands: cmds,
            run: if run.selected() == 1 { RunMode::Wait } else { RunMode::Auto },
            delay_ms: delay.value() as u64,
            color: col,
            theme: cur.theme.clone(),
            skip_commands: false,
        };
        pane::update(&win, &term, opts.clone());
        if run_now.is_active() {
            pane::run_commands(&term, &opts);
        }
        d.close();
        term.grab_focus();
    });
    d.present();
    first.grab_focus();
}

// Converts the current tab and its splits into a setup definition.
pub fn layout_from_window(win: &Win) -> Setup {
    fn walk(w: &gtk::Widget, panes: &mut BTreeMap<String, PaneDef>) -> Option<Layout> {
        if let Some(p) = w.downcast_ref::<gtk::Paned>() {
            let (a, b) = (p.start_child()?, p.end_child()?);
            let dir = if p.orientation() == gtk::Orientation::Horizontal { SplitDir::Vertical } else { SplitDir::Horizontal };
            let first = walk(&a, panes)?;
            let mut children = vec![first];
            match walk(&b, panes)? {
                // The loader nests extra children in the end slot, so flatten that side.
                Layout::Split { split, children: rest } if split == dir => children.extend(rest),
                other => children.push(other),
            }
            return Some(Layout::Split { split: dir, children });
        }
        if w.has_css_class(PANE_CLASS) {
            let term = split::terminals_in(w).into_iter().next()?;
            let o = pane::info(&term).opts;
            let name = format!("pane{}", panes.len() + 1);
            panes.insert(
                name.clone(),
                PaneDef {
                    title: o.title,
                    cwd: o.cwd,
                    commands: o.commands,
                    run: o.run,
                    delay_ms: o.delay_ms,
                    color: o.color,
                    theme: o.theme,
                },
            );
            return Some(Layout::Pane { pane: name });
        }
        None
    }

    let mut panes = BTreeMap::new();
    let mut tabs = Vec::new();
    if let Some(tab) = win.notebook.nth_page(win.notebook.current_page())
        && let Some(layout) = tab.first_child().and_then(|c| walk(&c, &mut panes))
    {
        let title = win
            .notebook
            .tab_label(&tab)
            .and_then(|l| l.downcast::<gtk::Label>().ok())
            .filter(|l| l.has_css_class("fixed-title"))
            .map(|l| l.label().to_string());
        tabs.push(TabDef { title, layout });
    }
    Setup { name: String::new(), description: String::new(), theme: None, tabs, panes }
}

pub fn save_layout(win: &Rc<Win>) {
    let mut setup = layout_from_window(win);
    let tab = win.notebook.nth_page(win.notebook.current_page());
    let current = tab.as_ref().map(|t| t.widget_name().to_string()).filter(|n| config::valid_setup_name(n));
    if let Some(n) = &current
        && let Ok(old) = config::load_setup(n)
    {
        setup.description = old.description;
    }
    let (d, grid, ok) = dialog(&win.window, "Save layout as setup", "Save");
    d.set_default_width(460);
    let name = gtk::Entry::builder().text(current.unwrap_or_default()).placeholder_text("frida").hexpand(true).activates_default(true).build();
    let desc = gtk::Entry::builder().text(setup.description.clone()).placeholder_text("What this setup is for").activates_default(true).build();
    grid.attach(&label("Name"), 0, 0, 1, 1);
    grid.attach(&name, 1, 0, 1, 1);
    grid.attach(&label("Description"), 0, 1, 1, 1);
    grid.attach(&desc, 1, 1, 1, 1);
    let n_panes = setup.panes.len();
    let summary = format!("Saves the current tab with its {n_panes} pane(s) and their commands. Letters, digits, - and _ only in the name.");
    grid.attach(&hint(&summary), 1, 2, 1, 1);

    let w = Rc::downgrade(win);
    let dd = d.downgrade();
    let first = name.clone();
    ok.connect_clicked(move |_| {
        let (Some(win), Some(d)) = (w.upgrade(), dd.upgrade()) else { return };
        let n = name.text().trim().to_string();
        if !config::valid_setup_name(&n) {
            return show_errors(&win.window, &["Use only letters, digits, - and _ in the name".into()]);
        }
        let mut s = setup.clone();
        s.description = desc.text().trim().to_string();
        let do_save = {
            let win = win.clone();
            let d = d.clone();
            let tab = tab.clone();
            move || match config::save_setup(&n, &s) {
                Ok(()) => {
                    if let Some(t) = &tab {
                        t.set_widget_name(&n);
                    }
                    win.window.set_title(Some(&format!("rterm — {n}")));
                    d.close();
                }
                Err(e) => show_errors(&win.window, &[e]),
            }
        };
        if config::setup_exists(name.text().trim()) {
            confirm(&d, &format!("Replace setup '{}'?", name.text().trim()), "Replace", do_save);
        } else {
            do_save();
        }
    });
    d.present();
    first.grab_focus();
}

// Yes/no question; runs `yes` when the confirm button is chosen.
pub fn confirm(parent: &impl IsA<gtk::Window>, message: &str, button: &str, yes: impl FnOnce() + 'static) {
    let alert = gtk::AlertDialog::builder().message(message).buttons(["Cancel", button]).cancel_button(0).default_button(1).modal(true).build();
    alert.choose(Some(parent), None::<&gio::Cancellable>, move |res| {
        if res == Ok(1) {
            yes();
        }
    });
}

// Asks for a single line of text; runs `done` with it.
pub fn ask_text(parent: &impl IsA<gtk::Window>, title: &str, initial: &str, done: impl Fn(String) -> bool + 'static) {
    let (d, grid, ok) = dialog(parent, title, "OK");
    d.set_default_width(380);
    let entry = gtk::Entry::builder().text(initial).hexpand(true).activates_default(true).build();
    grid.attach(&entry, 0, 0, 1, 1);
    let dd = d.downgrade();
    let e = entry.clone();
    ok.connect_clicked(move |_| {
        if done(e.text().trim().to_string())
            && let Some(d) = dd.upgrade()
        {
            d.close();
        }
    });
    d.present();
    entry.grab_focus();
}
