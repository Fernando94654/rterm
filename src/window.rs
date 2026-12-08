use crate::config::{Config, Layout, Setup, SplitDir};
use crate::pane::{self, PaneOpts};
use crate::split::{self, Dir, Removed, TAB_CLASS};
use crate::{editor, keys, picker};
use gtk::{gio, glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;
use vte4::{prelude::*, Terminal};

pub struct Win {
    pub window: gtk::ApplicationWindow,
    pub notebook: gtk::Notebook,
    pub cfg: Rc<Config>,
    // Name of the setup this window was opened from, used as the default when saving.
    last: RefCell<glib::WeakRef<Terminal>>,
}

impl Win {
    pub fn new(app: &gtk::Application, cfg: Rc<Config>) -> Rc<Self> {
        let notebook = gtk::Notebook::builder().scrollable(true).show_border(false).show_tabs(false).build();
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("rterm")
            .default_width(1000)
            .default_height(650)
            .child(&notebook)
            .build();
        window.add_css_class("rterm-window");
        let win = Rc::new(Self {
            window,
            notebook,
            cfg,
            last: RefCell::new(glib::WeakRef::new()),
        });
        // Keep the state alive for as long as the window exists.
        let keep = RefCell::new(Some(win.clone()));
        win.window.connect_destroy(move |_| drop(keep.borrow_mut().take()));

        // Capture phase so shortcuts run before the terminal consumes the key.
        let bindings = keys::bindings(&win.cfg).0;
        let debug = std::env::var_os("RTERM_DEBUG").is_some();
        let keyctl = gtk::EventControllerKey::new();
        keyctl.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(&win);
        keyctl.connect_key_pressed(move |_, key, _, state| {
            let action = keys::lookup(&bindings, key, state);
            if debug {
                eprintln!("rterm-debug: key={:?} state={state:?} action={action:?}", key.name());
            }
            match (action, w.upgrade()) {
                (Some(a), Some(win)) => {
                    win.run_action(a);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        win.window.add_controller(keyctl);

        // Same actions as named window actions, used by the right-click menu.
        for (name, _) in keys::ACTIONS {
            let action = gio::SimpleAction::new(&keys::action_name(name), None);
            let w = Rc::downgrade(&win);
            action.connect_activate(move |_, _| {
                if let Some(win) = w.upgrade() {
                    win.run_action(name);
                }
            });
            win.window.add_action(&action);
        }

        let nb = win.notebook.clone();
        let update = move || nb.set_show_tabs(nb.n_pages() > 1);
        let u = update.clone();
        win.notebook.connect_page_added(move |_, _, _| u());
        let w = Rc::downgrade(&win);
        win.notebook.connect_page_removed(move |nb, _, _| {
            update();
            if nb.n_pages() == 0
                && let Some(win) = w.upgrade() {
                    win.window.close();
                }
        });
        let w = Rc::downgrade(&win);
        win.notebook.connect_switch_page(move |_, page, _| {
            let Some(win) = w.upgrade() else { return };
            let page = page.clone();
            glib::idle_add_local_once(move || {
                let last = win.last.borrow().upgrade();
                let target = last.filter(|t| split::tab_of(t).is_some_and(|tab| tab.upcast_ref::<gtk::Widget>() == &page));
                if let Some(t) = target.or_else(|| split::terminals_in(&page).into_iter().next()) {
                    t.grab_focus();
                }
            });
        });
        win
    }

    pub fn present(&self) {
        self.window.present();
    }

    pub fn new_tab(self: &Rc<Self>, cwd: Option<String>) {
        let pane = pane::create(self, PaneOpts { cwd, ..Default::default() });
        self.add_tab(pane.upcast_ref(), None);
        focus_first(&pane);
    }

    pub fn add_tab(&self, child: &gtk::Widget, title: Option<&str>) -> gtk::Box {
        let tab = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tab.add_css_class(TAB_CLASS);
        tab.append(child);
        let label = gtk::Label::new(Some(title.unwrap_or("Terminal")));
        if title.is_some() {
            label.add_css_class("fixed-title");
        }
        let n = self.notebook.append_page(&tab, Some(&label));
        self.notebook.set_tab_reorderable(&tab, true);
        self.notebook.set_current_page(Some(n));
        tab
    }

    pub fn open_setup(self: &Rc<Self>, setup: &Setup, default_cwd: Option<String>, edit: bool) {
        let idle = self.idle_only_tab();
        let mut first: Option<gtk::Box> = None;
        for tabdef in &setup.tabs {
            let root = self.build_layout(setup, &tabdef.layout, &default_cwd, edit);
            let tab = self.add_tab(&root, tabdef.title.as_deref());
            // Remember the setup name only when the tab alone is the whole setup.
            if setup.tabs.len() == 1 {
                tab.set_widget_name(&setup.name);
            }
            first.get_or_insert(tab);
        }
        if let Some(tab) = first {
            if let Some(n) = self.notebook.page_num(&tab) {
                self.notebook.set_current_page(Some(n));
            }
            focus_first(&tab);
            if let Some(n) = idle.and_then(|t| self.notebook.page_num(&t)) {
                self.notebook.remove_page(Some(n));
            }
        }
        self.window.set_title(Some(&format!("rterm — {}", setup.name)));
    }

    // Returns the window's only tab if it holds one untouched shell, so a setup can replace it.
    fn idle_only_tab(&self) -> Option<gtk::Widget> {
        if self.notebook.n_pages() != 1 {
            return None;
        }
        let tab = self.notebook.nth_page(Some(0))?;
        let [term] = split::terminals_in(&tab).try_into().ok()?;
        let info = pane::info(&term);
        if !info.opts.commands.is_empty() {
            return None;
        }
        let pid = info.pid?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let tpgid = stat.rsplit(')').next()?.split_whitespace().nth(5)?;
        (tpgid == pid.to_string()).then_some(tab)
    }

    fn build_layout(self: &Rc<Self>, setup: &Setup, layout: &Layout, default_cwd: &Option<String>, edit: bool) -> gtk::Widget {
        match layout {
            Layout::Pane { pane } => {
                let def = setup.panes.get(pane).cloned().unwrap_or_default();
                let opts = PaneOpts {
                    title: def.title,
                    cwd: def.cwd.or_else(|| default_cwd.clone()),
                    commands: def.commands,
                    run: def.run,
                    delay_ms: def.delay_ms,
                    color: def.color,
                    theme: def.theme.or_else(|| setup.theme.clone()),
                    skip_commands: edit,
                };
                pane::create(self, opts).upcast()
            }
            Layout::Split { children, .. } if children.len() == 1 => self.build_layout(setup, &children[0], default_cwd, edit),
            Layout::Split { split, children } => {
                let orientation = match split {
                    SplitDir::Horizontal => gtk::Orientation::Vertical,
                    SplitDir::Vertical => gtk::Orientation::Horizontal,
                };
                let start = self.build_layout(setup, &children[0], default_cwd, edit);
                let rest = Layout::Split { split: *split, children: children[1..].to_vec() };
                let end = self.build_layout(setup, &rest, default_cwd, edit);
                gtk::Paned::builder()
                    .orientation(orientation)
                    .start_child(&start)
                    .end_child(&end)
                    .shrink_start_child(false)
                    .shrink_end_child(false)
                    .hexpand(true)
                    .vexpand(true)
                    .build()
                    .upcast()
            }
        }
    }

    pub fn on_focus(&self, t: &Terminal) {
        self.last.borrow().set(Some(t));
        let title = pane::display_title(t);
        self.window.set_title(Some(&format!("rterm — {title}")));
        if let Some(tab) = split::tab_of(t)
            && let Some(label) = self.notebook.tab_label(&tab).and_then(|l| l.downcast::<gtk::Label>().ok())
                && !label.has_css_class("fixed-title") {
                    label.set_label(&title);
                }
    }

    pub fn current_terminal(&self) -> Option<Terminal> {
        if let Some(t) = gtk::prelude::GtkWindowExt::focus(&self.window).and_then(|w| w.downcast::<Terminal>().ok()) {
            return Some(t);
        }
        let page = self.notebook.nth_page(self.notebook.current_page())?;
        if let Some(t) = self.last.borrow().upgrade()
            && split::tab_of(&t).is_some_and(|tab| tab.upcast_ref::<gtk::Widget>() == &page) {
                return Some(t);
            }
        split::terminals_in(&page).into_iter().next()
    }

    pub fn close_terminal(&self, t: &Terminal) {
        let Some(pane) = split::pane_of(t) else { return };
        if let Some(tab) = split::tab_of(&pane) {
            split::unzoom(&tab);
        }
        match split::remove(&pane) {
            Removed::Focus(Some(next)) => {
                next.grab_focus();
            }
            Removed::Focus(None) => {}
            Removed::TabEmpty(tab) => {
                if let Some(n) = self.notebook.page_num(&tab) {
                    self.notebook.remove_page(Some(n));
                }
            }
        };
    }

    fn split_current(self: &Rc<Self>, t: &Terminal, orientation: gtk::Orientation) {
        let Some(pane) = split::pane_of(t) else { return };
        if let Some(tab) = split::tab_of(&pane) {
            split::unzoom(&tab);
        }
        let info = pane::info(t);
        let opts = PaneOpts { cwd: pane::cwd_of(t), theme: info.opts.theme, color: info.opts.color, ..Default::default() };
        let new_pane = pane::create(self, opts);
        split::split(&pane, orientation, new_pane.upcast_ref());
        focus_first(&new_pane);
    }

    fn cycle_pane(&self, t: &Terminal, forward: bool) {
        let Some(tab) = split::tab_of(t) else { return };
        let all: Vec<Terminal> = split::terminals_in(&tab).into_iter().filter(|x| x.is_drawable()).collect();
        let Some(i) = all.iter().position(|x| x == t) else { return };
        let n = all.len();
        let j = if forward { (i + 1) % n } else { (i + n - 1) % n };
        all[j].grab_focus();
    }

    pub fn run_action(self: &Rc<Self>, name: &str) {
        let nb = &self.notebook;
        match name {
            "new_tab" => return self.new_tab(self.current_terminal().and_then(|t| pane::cwd_of(&t))),
            "new_window" => {
                let Some(app) = self.window.application() else { return };
                let w = Win::new(&app, self.cfg.clone());
                w.new_tab(self.current_terminal().and_then(|t| pane::cwd_of(&t)));
                return w.present();
            }
            "close_window" => return self.window.close(),
            "next_tab" | "prev_tab" => {
                let n = nb.n_pages();
                if n > 1 {
                    let cur = nb.current_page().unwrap_or(0);
                    let next = if name == "next_tab" { (cur + 1) % n } else { (cur + n - 1) % n };
                    nb.set_current_page(Some(next));
                }
                return;
            }
            "open_setup_picker" => return picker::open(self),
            "save_setup" => return editor::save_layout(self),
            _ => {}
        }
        let Some(t) = self.current_terminal() else { return };
        match name {
            "split_horizontal" => self.split_current(&t, gtk::Orientation::Vertical),
            "split_vertical" => self.split_current(&t, gtk::Orientation::Horizontal),
            "close_pane" => self.close_terminal(&t),
            "focus_up" | "focus_down" | "focus_left" | "focus_right" => {
                if let Some(n) = split::neighbor(&t, dir_of(name)) {
                    n.grab_focus();
                }
            }
            "resize_up" | "resize_down" | "resize_left" | "resize_right" => split::resize(&t, dir_of(name)),
            "next_pane" => self.cycle_pane(&t, true),
            "prev_pane" => self.cycle_pane(&t, false),
            "zoom_pane" => {
                if let Some(p) = split::pane_of(&t) {
                    split::toggle_zoom(&p);
                    t.grab_focus();
                }
            }
            "copy" => t.copy_clipboard_format(vte4::Format::Text),
            "paste" => t.paste_clipboard(),
            "font_bigger" => t.set_font_scale((t.font_scale() + 0.1).min(4.0)),
            "font_smaller" => t.set_font_scale((t.font_scale() - 0.1).max(0.3)),
            "font_reset" => t.set_font_scale(1.0),
            "edit_pane" => editor::edit_pane(self, &t),
            _ => {}
        }
    }
}

fn dir_of(name: &str) -> Dir {
    match name.rsplit('_').next() {
        Some("up") => Dir::Up,
        Some("down") => Dir::Down,
        Some("left") => Dir::Left,
        _ => Dir::Right,
    }
}

fn focus_first(w: &impl IsA<gtk::Widget>) {
    if let Some(t) = split::terminals_in(w).into_iter().next() {
        let t = t.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(t) = t.upgrade() {
                t.grab_focus();
            }
        });
    }
}

pub fn show_errors(parent: &impl IsA<gtk::Window>, errs: &[String]) {
    if errs.is_empty() {
        return;
    }
    for e in errs {
        eprintln!("rterm: {e}");
    }
    gtk::AlertDialog::builder()
        .message("rterm configuration problem")
        .detail(errs.join("\n"))
        .modal(true)
        .build()
        .show(Some(parent));
}
