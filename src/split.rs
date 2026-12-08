use gtk::prelude::*;
use vte4::Terminal;

pub const PANE_CLASS: &str = "rterm-pane";
pub const TAB_CLASS: &str = "rterm-tab";

#[derive(Clone, Copy, PartialEq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

fn ancestor_with_class(w: &gtk::Widget, class: &str) -> Option<gtk::Box> {
    let mut cur = Some(w.clone());
    while let Some(c) = cur {
        if c.has_css_class(class) {
            return c.downcast().ok();
        }
        cur = c.parent();
    }
    None
}

pub fn pane_of(w: &impl IsA<gtk::Widget>) -> Option<gtk::Box> {
    ancestor_with_class(w.upcast_ref(), PANE_CLASS)
}

pub fn tab_of(w: &impl IsA<gtk::Widget>) -> Option<gtk::Box> {
    ancestor_with_class(w.upcast_ref(), TAB_CLASS)
}

// All terminals below a widget, in visual tree order.
pub fn terminals_in(w: &impl IsA<gtk::Widget>) -> Vec<Terminal> {
    fn walk(w: &gtk::Widget, out: &mut Vec<Terminal>) {
        if let Some(t) = w.downcast_ref::<Terminal>() {
            out.push(t.clone());
            return;
        }
        let mut c = w.first_child();
        while let Some(child) = c {
            walk(&child, out);
            c = child.next_sibling();
        }
    }
    let mut out = Vec::new();
    walk(w.upcast_ref(), &mut out);
    out
}

fn replace_in_parent(old: &gtk::Widget, new: &gtk::Widget) {
    let Some(parent) = old.parent() else { return };
    if let Some(p) = parent.downcast_ref::<gtk::Paned>() {
        if p.start_child().as_ref() == Some(old) {
            p.set_start_child(Some(new));
        } else {
            p.set_end_child(Some(new));
        }
    } else if let Some(b) = parent.downcast_ref::<gtk::Box>() {
        b.insert_child_after(new, Some(old));
        b.remove(old);
    }
}

// Puts `new_pane` next to `pane`; Vertical orientation stacks them top/bottom.
pub fn split(pane: &gtk::Box, orientation: gtk::Orientation, new_pane: &gtk::Widget) {
    let paned = gtk::Paned::builder()
        .orientation(orientation)
        .resize_start_child(true)
        .resize_end_child(true)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .hexpand(true)
        .vexpand(true)
        .build();
    let size = if orientation == gtk::Orientation::Horizontal { pane.width() } else { pane.height() };
    replace_in_parent(pane.upcast_ref(), paned.upcast_ref());
    paned.set_start_child(Some(pane));
    paned.set_end_child(Some(new_pane));
    if size > 0 {
        paned.set_position(size / 2);
    }
}

pub enum Removed {
    // Focus this terminal next.
    Focus(Option<Terminal>),
    // The pane was the last one in its tab.
    TabEmpty(gtk::Box),
}

pub fn remove(pane: &gtk::Box) -> Removed {
    let Some(parent) = pane.parent() else { return Removed::Focus(None) };
    if let Some(p) = parent.downcast_ref::<gtk::Paned>() {
        let sibling = if p.start_child().as_ref() == Some(pane.upcast_ref()) { p.end_child() } else { p.start_child() };
        p.set_start_child(None::<&gtk::Widget>);
        p.set_end_child(None::<&gtk::Widget>);
        if let Some(s) = &sibling {
            replace_in_parent(p.upcast_ref(), s);
        }
        return Removed::Focus(sibling.and_then(|s| terminals_in(&s).into_iter().next()));
    }
    match tab_of(pane) {
        Some(tab) => Removed::TabEmpty(tab),
        None => Removed::Focus(None),
    }
}

pub fn is_zoomed(tab: &gtk::Box) -> bool {
    fn walk(w: &gtk::Widget) -> bool {
        let is_paned = w.downcast_ref::<gtk::Paned>().is_some();
        let mut c = w.first_child();
        while let Some(ch) = c {
            if (is_paned && !ch.is_visible()) || walk(&ch) {
                return true;
            }
            c = ch.next_sibling();
        }
        false
    }
    walk(tab.upcast_ref())
}

pub fn unzoom(tab: &gtk::Box) {
    fn walk(w: &gtk::Widget) {
        if let Some(p) = w.downcast_ref::<gtk::Paned>() {
            for c in [p.start_child(), p.end_child()].into_iter().flatten() {
                c.set_visible(true);
                walk(&c);
            }
        } else {
            let mut c = w.first_child();
            while let Some(ch) = c {
                walk(&ch);
                c = ch.next_sibling();
            }
        }
    }
    walk(tab.upcast_ref());
}

// Toggles hiding every sibling on the path from the pane to its tab.
pub fn toggle_zoom(pane: &gtk::Box) {
    let Some(tab) = tab_of(pane) else { return };
    if is_zoomed(&tab) {
        unzoom(&tab);
        return;
    }
    let mut cur: gtk::Widget = pane.clone().upcast();
    while let Some(parent) = cur.parent() {
        if let Some(p) = parent.downcast_ref::<gtk::Paned>() {
            let other = if p.start_child().as_ref() == Some(&cur) { p.end_child() } else { p.start_child() };
            if let Some(o) = other {
                o.set_visible(false);
            }
        }
        if parent == *tab.upcast_ref::<gtk::Widget>() {
            break;
        }
        cur = parent;
    }
}

// Finds the closest visible terminal in the given direction.
pub fn neighbor(cur: &Terminal, dir: Dir) -> Option<Terminal> {
    let tab = tab_of(cur)?;
    let r = cur.compute_bounds(&tab)?;
    let (rx0, ry0, rx1, ry1) = (r.x(), r.y(), r.x() + r.width(), r.y() + r.height());
    let mut best: Option<(f32, Terminal)> = None;
    for t in terminals_in(&tab) {
        if t == *cur || !t.is_drawable() {
            continue;
        }
        let Some(b) = t.compute_bounds(&tab) else { continue };
        let (bx0, by0, bx1, by1) = (b.x(), b.y(), b.x() + b.width(), b.y() + b.height());
        let overlap_y = by0 < ry1 && by1 > ry0;
        let overlap_x = bx0 < rx1 && bx1 > rx0;
        let dist = match dir {
            Dir::Left if overlap_y && bx1 <= rx0 + 2.0 => rx0 - bx1 + (by0 - ry0).abs() * 0.01,
            Dir::Right if overlap_y && bx0 >= rx1 - 2.0 => bx0 - rx1 + (by0 - ry0).abs() * 0.01,
            Dir::Up if overlap_x && by1 <= ry0 + 2.0 => ry0 - by1 + (bx0 - rx0).abs() * 0.01,
            Dir::Down if overlap_x && by0 >= ry1 - 2.0 => by0 - ry1 + (bx0 - rx0).abs() * 0.01,
            _ => continue,
        };
        if best.as_ref().is_none_or(|(d, _)| dist < *d) {
            best = Some((dist, t));
        }
    }
    best.map(|(_, t)| t)
}

// Moves the nearest matching divider in the arrow's direction.
pub fn resize(cur: &Terminal, dir: Dir) {
    const STEP: i32 = 20;
    let want = match dir {
        Dir::Left | Dir::Right => gtk::Orientation::Horizontal,
        Dir::Up | Dir::Down => gtk::Orientation::Vertical,
    };
    let mut w = cur.parent();
    while let Some(p) = w {
        if let Some(paned) = p.downcast_ref::<gtk::Paned>()
            && paned.orientation() == want {
                let delta = if matches!(dir, Dir::Left | Dir::Up) { -STEP } else { STEP };
                paned.set_position((paned.position() + delta).max(0));
                return;
            }
        if p.has_css_class(TAB_CLASS) {
            return;
        }
        w = p.parent();
    }
}
