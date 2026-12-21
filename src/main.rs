use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, CssProvider, DropDown, Entry,
    Label, Orientation, Picture, ProgressBar, ScrolledWindow, Settings, Stack,
    StackTransitionType, StringList, TextView,
};
use std::cell::RefCell;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const LOGO_PNG: &[u8] = include_bytes!("../../slick-shell/assets/logo.png");
const CSS_DARK: &str = include_str!("style_dark.css");
const CSS_LIGHT: &str = include_str!("style_light.css");

#[derive(Clone)]
struct PartInfo {
    path: String,
    name: String,
    size_label: String,
    size_mib: u64,
}

#[derive(Clone)]
struct StagedPart {
    dev_label: String,
    is_free: bool,
    size_mib: u64,
    fs: String,
    mount: String,
    format: bool,
}

#[derive(Clone)]
struct DiskInfo {
    path: String,
    size_gib: f64,
    model: String,
    partitions: String,
    part_list: Vec<PartInfo>,
}

enum InstallMsg {
    Log(String),
    Progress(f64, String),
    Finished(Result<(), String>),
}

#[derive(Clone)]
struct StepIndicator {
    num: Label,
    label: Label,
}

fn set_step_state(steps: &[StepIndicator], active_idx: usize, finished_ok: bool) {
    for (i, s) in steps.iter().enumerate() {
        s.num.remove_css_class("active");
        s.num.remove_css_class("done");
        s.label.remove_css_class("active");
        s.label.remove_css_class("done");

        if i < active_idx || (i == active_idx && finished_ok) {
            s.num.add_css_class("done");
            s.num.set_text("✓");
            s.label.add_css_class("done");
        } else if i == active_idx {
            s.num.add_css_class("active");
            s.num.set_text(&(i + 1).to_string());
            s.label.add_css_class("active");
        } else {
            s.num.set_text(&(i + 1).to_string());
        }
    }
}

fn load_timezones() -> Vec<(String, String)> {
    let mut zones = Vec::new();
    let root = Path::new("/usr/share/zoneinfo");
    let regions = [
        "Europe", "America", "Asia", "Africa", "Australia", "Pacific", "Atlantic", "Indian",
    ];
    if root.is_dir() {
        for reg in regions {
            let rdir = root.join(reg);
            if let Ok(entries) = fs::read_dir(&rdir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_file() {
                        if let Some(city) = p.file_name().and_then(|s| s.to_str()) {
                            let id = format!("{reg}/{city}");
                            let disp = format!("{reg} - {}", city.replace('_', " "));
                            zones.push((id, disp));
                        }
                    } else if p.is_dir() {
                        if let Some(sub) = p.file_name().and_then(|s| s.to_str()) {
                            if let Ok(sub_e) = fs::read_dir(&p) {
                                for se in sub_e.flatten() {
                                    if se.path().is_file() {
                                        if let Some(city) = se.file_name().to_str()
                                        {
                                            let id = format!("{reg}/{sub}/{city}");
                                            let disp = format!(
                                                "{reg} - {} ({})",
                                                city.replace('_', " "),
                                                sub.replace('_', " ")
                                            );
                                            zones.push((id, disp));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        zones.push(("UTC".into(), "UTC (Coordinated Universal Time)".into()));
        zones.sort_by(|a, b| a.0.cmp(&b.0));
    }
    if zones.is_empty() {
        for &(id, disp) in &[
            ("Europe/Warsaw", "Europe - Warsaw (Poland)"),
            ("Europe/Berlin", "Europe - Berlin (Germany)"),
            ("Europe/London", "Europe - London (UK)"),
            ("Europe/Paris", "Europe - Paris (France)"),
            ("Europe/Madrid", "Europe - Madrid (Spain)"),
            ("Europe/Rome", "Europe - Rome (Italy)"),
            ("Europe/Amsterdam", "Europe - Amsterdam (Netherlands)"),
            ("Europe/Prague", "Europe - Prague (Czechia)"),
            ("Europe/Vienna", "Europe - Vienna (Austria)"),
            ("Europe/Stockholm", "Europe - Stockholm (Sweden)"),
            ("Europe/Kyiv", "Europe - Kyiv (Ukraine)"),
            ("America/New_York", "America - New York (US Eastern)"),
            ("America/Chicago", "America - Chicago (US Central)"),
            ("America/Los_Angeles", "America - Los Angeles (US Pacific)"),
            ("America/Toronto", "America - Toronto (Canada)"),
            ("America/Sao_Paulo", "America - Sao Paulo (Brazil)"),
            ("Asia/Tokyo", "Asia - Tokyo (Japan)"),
            ("Asia/Seoul", "Asia - Seoul (South Korea)"),
            ("Asia/Singapore", "Asia - Singapore"),
            ("Australia/Sydney", "Australia - Sydney"),
            ("UTC", "UTC (Coordinated Universal Time)"),
        ] {
            zones.push((id.to_string(), disp.to_string()));
        }
    }
    zones
}

fn load_keyboard_layouts() -> Vec<(String, String)> {
    let mut layouts = Vec::new();
    if let Ok(raw) = fs::read_to_string("/usr/share/X11/xkb/rules/base.lst") {
        let mut in_layout = false;
        for line in raw.lines() {
            let t = line.trim();
            if t.starts_with("! layout") {
                in_layout = true;
                continue;
            }
            if in_layout {
                if t.starts_with('!') || t.is_empty() {
                    break;
                }
                if let Some((code, desc)) = t.split_once(char::is_whitespace) {
                    let c = code.trim();
                    let d = desc.trim();
                    if !c.is_empty() && !d.is_empty() {
                        layouts.push((c.to_string(), format!("{d} ({c})")));
                    }
                }
            }
        }
    }
    if layouts.is_empty() {
        for &(code, desc) in &[
            ("pl", "Polish (pl)"),
            ("us", "English US (us)"),
            ("gb", "English UK (gb)"),
            ("de", "German (de)"),
            ("fr", "French (fr)"),
            ("es", "Spanish (es)"),
            ("it", "Italian (it)"),
            ("pt", "Portuguese (pt)"),
            ("nl", "Dutch (nl)"),
            ("se", "Swedish (se)"),
            ("no", "Norwegian (no)"),
            ("dk", "Danish (dk)"),
            ("fi", "Finnish (fi)"),
            ("cz", "Czech (cz)"),
            ("sk", "Slovak (sk)"),
            ("ua", "Ukrainian (ua)"),
            ("ru", "Russian (ru)"),
            ("ch", "Swiss (ch)"),
            ("at", "Austrian (at)"),
            ("be", "Belgian (be)"),
            ("ca", "Canadian (ca)"),
            ("br", "Brazilian (br)"),
            ("tr", "Turkish (tr)"),
            ("jp", "Japanese (jp)"),
            ("kr", "Korean (kr)"),
        ] {
            layouts.push((code.to_string(), desc.to_string()));
        }
    }
    layouts
}

fn make_searchable_list(
    items: Vec<(String, String)>,
    selected: Rc<RefCell<String>>,
    selected_lbl: &Label,
    search_placeholder: &str,
) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 8);
    let search = Entry::builder().placeholder_text(search_placeholder).build();
    search.add_css_class("input-entry");
    container.append(&search);

    let list_box = GtkBox::new(Orientation::Vertical, 2);
    let scroll = ScrolledWindow::builder()
        .min_content_height(300)
        .max_content_height(380)
        .vexpand(true)
        .child(&list_box)
        .build();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.add_css_class("list-scroll");
    container.append(&scroll);

    let items_rc = Rc::new(items);
    let lbl_c = selected_lbl.clone();
    let render: Rc<Box<dyn Fn(&str)>> = {
        let items_c = Rc::clone(&items_rc);
        let lb = list_box.clone();
        let sel = Rc::clone(&selected);
        let lbl_inner = lbl_c.clone();
        Rc::new(Box::new(move |query: &str| {
            while let Some(ch) = lb.first_child() {
                lb.remove(&ch);
            }
            let q = query.trim().to_lowercase();
            let btns: Rc<RefCell<Vec<(String, Button)>>> = Rc::new(RefCell::new(Vec::new()));
            let cur_sel = sel.borrow().clone();
            let mut shown = 0usize;
            for (id, disp) in items_c.iter() {
                if !q.is_empty()
                    && !id.to_lowercase().contains(&q)
                    && !disp.to_lowercase().contains(&q)
                {
                    continue;
                }
                let b = Button::with_label(disp);
                b.add_css_class("list-row");
                if let Some(l) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
                    l.set_xalign(0.0);
                    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                }
                if id == &cur_sel {
                    b.add_css_class("selected");
                }
                btns.borrow_mut().push((id.clone(), b.clone()));
                lb.append(&b);
                shown += 1;
                if q.is_empty() && shown >= 120 {
                    break;
                }
            }
            let btns_all = Rc::clone(&btns);
            for (id, b) in btns.borrow().iter() {
                let id_c = id.clone();
                let sel_c = Rc::clone(&sel);
                let ba = Rc::clone(&btns_all);
                let lbl_upd = lbl_inner.clone();
                b.connect_clicked(move |_| {
                    *sel_c.borrow_mut() = id_c.clone();
                    lbl_upd.set_text(&format!("Selected: {id_c}"));
                    for (bid, btn) in ba.borrow().iter() {
                        if bid == &id_c {
                            btn.add_css_class("selected");
                        } else {
                            btn.remove_css_class("selected");
                        }
                    }
                });
            }
        }))
    };

    render("");
    let render_c = Rc::clone(&render);
    search.connect_changed(move |e| render_c(&e.text()));
    container
}

fn read_disk_partitions(sys_dir: &Path, dev_name: &str) -> (String, Vec<PartInfo>) {
    let mut labels = Vec::new();
    let mut list = Vec::new();
    if let Ok(entries) = fs::read_dir(sys_dir) {
        for entry in entries.flatten() {
            let pname = entry.file_name().to_string_lossy().into_owned();
            if !pname.starts_with(dev_name) || pname == dev_name {
                continue;
            }
            let sectors: u64 = fs::read_to_string(entry.path().join("size"))
                .unwrap_or_default()
                .trim()
                .parse()
                .unwrap_or(0);
            if sectors > 0 {
                let mib_u64 = (sectors * 512) / (1024 * 1024);
                let gib = (sectors * 512) as f64 / (1024.0 * 1024.0 * 1024.0);
                let size_label = if gib >= 1.0 {
                    format!("{gib:.1}G")
                } else {
                    let mib = (sectors * 512) as f64 / (1024.0 * 1024.0);
                    format!("{mib:.0}M")
                };
                labels.push(format!("{pname} ({size_label})"));
                list.push(PartInfo {
                    path: format!("/dev/{pname}"),
                    name: pname,
                    size_label,
                    size_mib: mib_u64.max(1),
                });
            }
        }
    }
    labels.sort();
    list.sort_by(|a, b| a.path.cmp(&b.path));
    let summary = if labels.is_empty() {
        "No existing partitions".to_string()
    } else {
        format!("Partitions: {}", labels.join(", "))
    };
    (summary, list)
}

fn detect_disks() -> Vec<DiskInfo> {
    let mut disks = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/block") else {
        return disks;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("loop")
            || name.starts_with("ram")
            || name.starts_with("sr")
            || name.starts_with("zram")
            || name.starts_with("dm-")
        {
            continue;
        }
        let sys_dir = entry.path();
        let sectors: u64 = fs::read_to_string(sys_dir.join("size"))
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        let model = fs::read_to_string(sys_dir.join("device/model"))
            .unwrap_or_else(|_| "Block Drive".to_string())
            .trim()
            .to_string();
        let (partitions, part_list) = read_disk_partitions(&sys_dir, &name);
        disks.push(DiskInfo {
            path: format!("/dev/{name}"),
            size_gib: (sectors * 512) as f64 / (1024.0 * 1024.0 * 1024.0),
            model,
            partitions,
            part_list,
        });
    }
    disks.sort_by(|a, b| a.path.cmp(&b.path));
    disks
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for n in chars.by_ref() {
                if n == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn read_theme() -> String {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/slick".into());
    fs::read_to_string(format!("{home}/.config/slickos/theme"))
        .map(|s| if s.trim() == "light" { "light" } else { "dark" }.to_string())
        .unwrap_or_else(|_| "dark".to_string())
}

fn apply_theme(provider: &CssProvider, theme: &str) {
    let css = if theme == "light" { CSS_LIGHT } else { CSS_DARK };
    provider.load_from_data(css);
    if let Some(settings) = Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(theme != "light");
    }
}

fn make_option_group(
    options: &[(&str, &str)],
    default_val: &str,
    selected: Rc<RefCell<String>>,
    on_change: Option<Box<dyn Fn(&str)>>,
) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 8);
    let btns: Rc<RefCell<Vec<(String, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for &(val, label) in options {
        let b = Button::with_label(label);
        b.add_css_class("opt-pill");
        if val == default_val {
            b.add_css_class("selected");
        }
        btns.borrow_mut().push((val.to_string(), b.clone()));
        row.append(&b);
    }
    let on_change_rc = on_change.map(Rc::new);
    let all_btns = Rc::clone(&btns);
    for (val, b) in btns.borrow().iter() {
        let v_c = val.clone();
        let sel_c = Rc::clone(&selected);
        let btns_c = Rc::clone(&all_btns);
        let cb_c = on_change_rc.clone();
        b.connect_clicked(move |_| {
            *sel_c.borrow_mut() = v_c.clone();
            for (name, btn) in btns_c.borrow().iter() {
                if name == &v_c {
                    btn.add_css_class("selected");
                } else {
                    btn.remove_css_class("selected");
                }
            }
            if let Some(ref cb) = cb_c {
                cb(&v_c);
            }
        });
    }
    row
}

fn make_theme_preview_card(is_dark: bool, label_text: &str) -> Button {
    let btn = Button::new();
    btn.add_css_class("theme-card");
    btn.set_hexpand(true);
    let outer = GtkBox::new(Orientation::Vertical, 8);

    let screen = GtkBox::new(Orientation::Vertical, 0);
    screen.add_css_class(if is_dark { "mini-screen-dark" } else { "mini-screen-light" });
    let win = GtkBox::new(Orientation::Vertical, 4);
    win.add_css_class(if is_dark { "mini-win-dark" } else { "mini-win-light" });
    let l1 = GtkBox::new(Orientation::Horizontal, 0);
    l1.add_css_class(if is_dark { "mini-line-dark" } else { "mini-line-light" });
    let l2 = GtkBox::new(Orientation::Horizontal, 0);
    l2.add_css_class(if is_dark { "mini-line-dark" } else { "mini-line-light" });
    l2.set_margin_end(24);
    win.append(&l1);
    win.append(&l2);
    screen.append(&win);

    let lbl = Label::new(Some(label_text));
    lbl.add_css_class("theme-lbl");
    outer.append(&screen);
    outer.append(&lbl);
    btn.set_child(Some(&outer));
    btn
}

fn populate_disks(
    disk_list: &GtkBox,
    selected_disk: &Rc<RefCell<Option<DiskInfo>>>,
    next_btn: &Button,
    empty_hint: &Label,
    on_select: &Rc<Box<dyn Fn()>>,
) {
    while let Some(child) = disk_list.first_child() {
        disk_list.remove(&child);
    }
    *selected_disk.borrow_mut() = None;
    next_btn.set_sensitive(false);

    let disks = detect_disks();
    if disks.is_empty() {
        empty_hint.set_visible(true);
        return;
    }
    empty_hint.set_visible(false);

    let btns: Rc<RefCell<Vec<(DiskInfo, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for (idx, d) in disks.iter().enumerate() {
        let btn = Button::new();
        btn.add_css_class("disk-btn");
        let row = GtkBox::new(Orientation::Horizontal, 10);

        let left = GtkBox::new(Orientation::Vertical, 2);
        left.set_hexpand(true);
        let path_lbl = Label::new(Some(&d.path));
        path_lbl.set_xalign(0.0);
        path_lbl.add_css_class("disk-path");
        let meta_lbl = Label::new(Some(&format!("{} - {}", d.model, d.partitions)));
        meta_lbl.set_xalign(0.0);
        meta_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        meta_lbl.add_css_class("disk-meta");
        left.append(&path_lbl);
        left.append(&meta_lbl);

        let size_lbl = Label::new(Some(&format!("{:.1} GiB", d.size_gib)));
        size_lbl.add_css_class("size-pill");
        size_lbl.set_valign(Align::Center);

        row.append(&left);
        row.append(&size_lbl);
        btn.set_child(Some(&row));

        if idx == 0 {
            btn.add_css_class("selected");
            *selected_disk.borrow_mut() = Some(d.clone());
            next_btn.set_sensitive(true);
        }

        btns.borrow_mut().push((d.clone(), btn.clone()));
        disk_list.append(&btn);
    }
    on_select();

    let btns_rc = Rc::clone(&btns);
    for (disk, btn) in btns_rc.borrow().iter() {
        let disk_c = disk.clone();
        let btns_all = Rc::clone(&btns_rc);
        let sel_c = Rc::clone(selected_disk);
        let nb = next_btn.clone();
        let cb_c = Rc::clone(on_select);
        btn.connect_clicked(move |_| {
            *sel_c.borrow_mut() = Some(disk_c.clone());
            for (d, b) in btns_all.borrow().iter() {
                if d.path == disk_c.path {
                    b.add_css_class("selected");
                } else {
                    b.remove_css_class("selected");
                }
            }
            nb.set_sensitive(true);
            cb_c();
        });
    }
}

fn make_step_row(num_str: &str, text: &str) -> (GtkBox, StepIndicator) {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    row.add_css_class("step-row");
    let num = Label::new(Some(num_str));
    num.add_css_class("step-num");
    num.set_halign(Align::Center);
    num.set_valign(Align::Center);
    let label = Label::new(Some(text));
    label.add_css_class("step-label");
    label.set_xalign(0.0);
    row.append(&num);
    row.append(&label);
    (row, StepIndicator { num, label })
}

fn build_ui(app: &Application) {
    let provider = CssProvider::new();
    let initial_theme = read_theme();
    apply_theme(&provider, &initial_theme);
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let win = ApplicationWindow::builder()
        .application(app)
        .title("Install SlickOS")
        .default_width(1200)
        .default_height(760)
        .resizable(true)
        .build();
    win.add_css_class("installer-win");
    win.maximize();

    let root = GtkBox::new(Orientation::Horizontal, 0);

    // Calamares-style glass sidebar
    let sidebar = GtkBox::new(Orientation::Vertical, 18);
    sidebar.add_css_class("sidebar");

    let brand_row = GtkBox::new(Orientation::Horizontal, 10);
    let gbytes = glib::Bytes::from_static(LOGO_PNG);
    if let Ok(tex) = gdk::Texture::from_bytes(&gbytes) {
        let pic = Picture::for_paintable(&tex);
        pic.set_size_request(34, 34);
        pic.set_can_shrink(true);
        brand_row.append(&pic);
    }
    let brand_text = GtkBox::new(Orientation::Vertical, 1);
    let b_title = Label::new(Some("SlickOS"));
    b_title.set_xalign(0.0);
    b_title.add_css_class("brand-title");
    let b_sub = Label::new(Some("System Installer"));
    b_sub.set_xalign(0.0);
    b_sub.add_css_class("brand-badge");
    brand_text.append(&b_title);
    brand_text.append(&b_sub);
    brand_row.append(&brand_text);
    sidebar.append(&brand_row);

    let steps_box = GtkBox::new(Orientation::Vertical, 4);
    let (r1, s1) = make_step_row("1", "Welcome");
    let (r2, s2) = make_step_row("2", "Location");
    let (r3, s3) = make_step_row("3", "Keyboard");
    let (r4, s4) = make_step_row("4", "Partitions");
    let (r5, s5) = make_step_row("5", "Users");
    let (r6, s6) = make_step_row("6", "Summary");
    let (r7, s7) = make_step_row("7", "Install");
    for r in [&r1, &r2, &r3, &r4, &r5, &r6, &r7] {
        steps_box.append(r);
    }
    sidebar.append(&steps_box);

    let side_spacer = GtkBox::new(Orientation::Vertical, 0);
    side_spacer.set_vexpand(true);
    sidebar.append(&side_spacer);

    let side_foot = Label::new(Some("SlickOS 0.1 (glibc)"));
    side_foot.set_xalign(0.0);
    side_foot.add_css_class("sidebar-foot");
    sidebar.append(&side_foot);

    let steps = Rc::new(vec![s1, s2, s3, s4, s5, s6, s7]);
    set_step_state(&steps, 0, false);

    let right_pane = GtkBox::new(Orientation::Vertical, 0);
    right_pane.set_hexpand(true);
    right_pane.add_css_class("right-pane");

    let (mon_w, mon_h) = gdk::Display::default()
        .and_then(|d| d.monitors().item(0))
        .and_then(|o| o.downcast::<gdk::Monitor>().ok())
        .map(|m| {
            let g = m.geometry();
            (g.width().max(800), g.height().max(600))
        })
        .unwrap_or((1280, 720));

    let stack = Stack::new();
    stack.set_halign(Align::Center);
    stack.set_valign(Align::Fill);
    stack.set_size_request((mon_w * 56 / 100).clamp(620, 900), -1);
    stack.set_vexpand(true);
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(150);

    // State
    let sel_tz = Rc::new(RefCell::new("Europe/Warsaw".to_string()));
    let sel_keymap = Rc::new(RefCell::new("pl".to_string()));
    let sel_theme = Rc::new(RefCell::new(initial_theme.clone()));
    let sel_fs = Rc::new(RefCell::new("ext4".to_string()));
    let sel_bl = Rc::new(RefCell::new("limine".to_string()));
    let sel_part_mode = Rc::new(RefCell::new("auto".to_string()));
    let sel_swap_mib = Rc::new(RefCell::new("0".to_string()));
    let sel_format_efi = Rc::new(RefCell::new("yes".to_string()));
    let man_efi_path = Rc::new(RefCell::new(String::new()));
    let man_root_path = Rc::new(RefCell::new(String::new()));
    let man_swap_path = Rc::new(RefCell::new(String::new()));
    let staged_layout_arg: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let selected_disk: Rc<RefCell<Option<DiskInfo>>> = Rc::new(RefCell::new(None));

    // Step 1: Welcome (miniature theme previews + readiness checks)
    let p_welcome = GtkBox::new(Orientation::Vertical, 12);
    p_welcome.add_css_class("content-pane");
    let pw_t = Label::new(Some("Welcome to SlickOS"));
    pw_t.set_xalign(0.0);
    pw_t.add_css_class("page-title");
    let pw_s = Label::new(Some(
        "Choose your preferred look and verify system readiness before installing.",
    ));
    pw_s.set_xalign(0.0);
    pw_s.set_wrap(true);
    pw_s.add_css_class("page-subtitle");
    p_welcome.append(&pw_t);
    p_welcome.append(&pw_s);

    let th_lbl = Label::new(Some("APPEARANCE"));
    th_lbl.set_xalign(0.0);
    th_lbl.add_css_class("section-label");
    let theme_cards_row = GtkBox::new(Orientation::Horizontal, 12);
    theme_cards_row.set_homogeneous(true);
    let dark_card = make_theme_preview_card(true, "Dark");
    let light_card = make_theme_preview_card(false, "Light");
    if initial_theme == "light" {
        light_card.add_css_class("selected");
    } else {
        dark_card.add_css_class("selected");
    }
    {
        let dc = dark_card.clone();
        let lc = light_card.clone();
        let st = Rc::clone(&sel_theme);
        let prov = provider.clone();
        dark_card.connect_clicked(move |_| {
            *st.borrow_mut() = "dark".into();
            dc.add_css_class("selected");
            lc.remove_css_class("selected");
            apply_theme(&prov, "dark");
        });
    }
    {
        let dc = dark_card.clone();
        let lc = light_card.clone();
        let st = Rc::clone(&sel_theme);
        let prov = provider.clone();
        light_card.connect_clicked(move |_| {
            *st.borrow_mut() = "light".into();
            lc.add_css_class("selected");
            dc.remove_css_class("selected");
            apply_theme(&prov, "light");
        });
    }
    theme_cards_row.append(&dark_card);
    theme_cards_row.append(&light_card);
    p_welcome.append(&th_lbl);
    p_welcome.append(&theme_cards_row);

    let chk_lbl = Label::new(Some("SYSTEM CHECKS"));
    chk_lbl.set_xalign(0.0);
    chk_lbl.add_css_class("section-label");
    p_welcome.append(&chk_lbl);

    let efi_ok = Path::new("/sys/firmware/efi").exists();
    let has_disks = !detect_disks().is_empty();
    for (ok, msg) in [
        (efi_ok, if efi_ok { "UEFI firmware detected" } else { "Legacy BIOS mode (Limine supported)" }),
        (has_disks, if has_disks { "Storage device available" } else { "No storage device detected yet" }),
        (true, "Live image ready (/mnt/lower)"),
    ] {
        let r = Label::new(Some(&format!("{}  {msg}", if ok { "✓" } else { "•" })));
        r.set_xalign(0.0);
        r.add_css_class("check-row");
        p_welcome.append(&r);
    }

    let pw_sp = GtkBox::new(Orientation::Vertical, 0);
    pw_sp.set_vexpand(true);
    p_welcome.append(&pw_sp);
    let pw_ft = GtkBox::new(Orientation::Horizontal, 10);
    pw_ft.set_halign(Align::End);
    let pw_next = Button::with_label("Next");
    pw_next.add_css_class("primary-btn");
    pw_ft.append(&pw_next);
    p_welcome.append(&pw_ft);

    // Step 2: Location (searchable list of all zoneinfo timezones)
    let p_loc = GtkBox::new(Orientation::Vertical, 10);
    p_loc.add_css_class("content-pane");
    let pl_t = Label::new(Some("Location & Timezone"));
    pl_t.set_xalign(0.0);
    pl_t.add_css_class("page-title");
    let pl_sel_lbl = Label::new(Some("Selected: Europe/Warsaw"));
    pl_sel_lbl.set_xalign(0.0);
    pl_sel_lbl.add_css_class("page-subtitle");
    p_loc.append(&pl_t);
    p_loc.append(&pl_sel_lbl);

    let tz_list_ui = make_searchable_list(
        load_timezones(),
        Rc::clone(&sel_tz),
        &pl_sel_lbl,
        "Search city or region (e.g. Warsaw, London, New York)...",
    );
    p_loc.append(&tz_list_ui);

    let pl_ft = GtkBox::new(Orientation::Horizontal, 10);
    pl_ft.set_halign(Align::End);
    let pl_back = Button::with_label("Back");
    pl_back.add_css_class("ghost-btn");
    let pl_next = Button::with_label("Next");
    pl_next.add_css_class("primary-btn");
    pl_ft.append(&pl_back);
    pl_ft.append(&pl_next);
    p_loc.append(&pl_ft);

    // Step 3: Keyboard (searchable list of all XKB layouts + test box)
    let p_kb = GtkBox::new(Orientation::Vertical, 10);
    p_kb.add_css_class("content-pane");
    let pk_t = Label::new(Some("Keyboard Layout"));
    pk_t.set_xalign(0.0);
    pk_t.add_css_class("page-title");
    let pk_sel_lbl = Label::new(Some("Selected: pl"));
    pk_sel_lbl.set_xalign(0.0);
    pk_sel_lbl.add_css_class("page-subtitle");
    p_kb.append(&pk_t);
    p_kb.append(&pk_sel_lbl);

    let kb_list_ui = make_searchable_list(
        load_keyboard_layouts(),
        Rc::clone(&sel_keymap),
        &pk_sel_lbl,
        "Search keyboard layout (e.g. Polish, English, German)...",
    );
    p_kb.append(&kb_list_ui);

    let kb_test_entry = Entry::builder()
        .placeholder_text("Type here to test your keyboard...")
        .build();
    kb_test_entry.add_css_class("input-entry");
    p_kb.append(&kb_test_entry);

    let pk_ft = GtkBox::new(Orientation::Horizontal, 10);
    pk_ft.set_halign(Align::End);
    let pk_back = Button::with_label("Back");
    pk_back.add_css_class("ghost-btn");
    let pk_next = Button::with_label("Next");
    pk_next.add_css_class("primary-btn");
    pk_ft.append(&pk_back);
    pk_ft.append(&pk_next);
    p_kb.append(&pk_ft);

fn make_method_button(title: &str, desc: &str, selected: bool) -> Button {
    let btn = Button::new();
    btn.add_css_class("method-row");
    if selected {
        btn.add_css_class("selected");
    }
    let row = GtkBox::new(Orientation::Horizontal, 12);
    let radio = GtkBox::new(Orientation::Vertical, 0);
    radio.add_css_class("method-radio");
    radio.set_valign(Align::Center);

    let txt = GtkBox::new(Orientation::Vertical, 2);
    let t_lbl = Label::new(Some(title));
    t_lbl.set_xalign(0.0);
    t_lbl.add_css_class("method-title");
    let d_lbl = Label::new(Some(desc));
    d_lbl.set_xalign(0.0);
    d_lbl.set_wrap(true);
    d_lbl.add_css_class("method-desc");
    txt.append(&t_lbl);
    txt.append(&d_lbl);

    row.append(&radio);
    row.append(&txt);
    btn.set_child(Some(&row));
    btn
}

fn make_legend_item(dot_cls: &str, name: &str, sub: &str) -> GtkBox {
    let item = GtkBox::new(Orientation::Horizontal, 6);
    let dot = GtkBox::new(Orientation::Vertical, 0);
    dot.add_css_class("legend-dot");
    dot.add_css_class(dot_cls);
    dot.set_valign(Align::Center);

    let col = GtkBox::new(Orientation::Vertical, 0);
    let n_lbl = Label::new(Some(name));
    n_lbl.set_xalign(0.0);
    n_lbl.add_css_class("legend-name");
    let s_lbl = Label::new(Some(sub));
    s_lbl.set_xalign(0.0);
    s_lbl.add_css_class("legend-sub");
    col.append(&n_lbl);
    col.append(&s_lbl);

    item.append(&dot);
    item.append(&col);
    item
}

    // Step 4: Partitions & Bootloader (Calamares-inspired layout in SlickOS style)
    let p_part = GtkBox::new(Orientation::Vertical, 10);
    p_part.add_css_class("content-pane");
    let pp_t = Label::new(Some("Partitions & Bootloader"));
    pp_t.set_xalign(0.0);
    pp_t.add_css_class("page-title");
    p_part.append(&pp_t);

    // Top bar: Select storage device: [DropDown] [Rescan]
    let dev_bar = GtkBox::new(Orientation::Horizontal, 8);
    let dev_lbl = Label::new(Some("Select storage device:"));
    dev_lbl.add_css_class("legend-name");

    let disk_list_rc: Rc<RefCell<Vec<DiskInfo>>> = Rc::new(RefCell::new(Vec::new()));
    let disk_dropdown = DropDown::new(Option::<StringList>::None, gtk4::Expression::NONE);
    disk_dropdown.set_hexpand(true);
    disk_dropdown.add_css_class("disk-dropdown");

    let rescan_btn = Button::with_label("Rescan");
    rescan_btn.add_css_class("rescan-btn");

    dev_bar.append(&dev_lbl);
    dev_bar.append(&disk_dropdown);
    dev_bar.append(&rescan_btn);
    p_part.append(&dev_bar);

    let empty_hint = Label::new(Some("No writable disks detected. Click Rescan after attaching a drive."));
    empty_hint.set_xalign(0.0);
    empty_hint.add_css_class("warn-hint");
    empty_hint.set_visible(false);
    p_part.append(&empty_hint);

    // Method 1: Erase disk
    let erase_btn = make_method_button(
        "Erase disk",
        "This will delete all data currently present on the selected storage device.",
        true,
    );
    p_part.append(&erase_btn);

    let erase_opts = GtkBox::new(Orientation::Horizontal, 18);
    erase_opts.set_margin_start(28);
    let fs_col = GtkBox::new(Orientation::Vertical, 4);
    let fs_lbl = Label::new(Some("FILESYSTEM"));
    fs_lbl.set_xalign(0.0);
    fs_lbl.add_css_class("section-label");
    fs_col.append(&fs_lbl);

    let swap_col = GtkBox::new(Orientation::Vertical, 4);
    let swap_lbl = Label::new(Some("SWAP"));
    swap_lbl.set_xalign(0.0);
    swap_lbl.add_css_class("section-label");
    swap_col.append(&swap_lbl);
    erase_opts.append(&fs_col);
    erase_opts.append(&swap_col);
    p_part.append(&erase_opts);

    // Method 2: Manual partitioning (opens Calamares-style partition editor)
    let manual_btn = make_method_button(
        "Manual partitioning",
        "You can create or resize partitions yourself.",
        false,
    );
    p_part.append(&manual_btn);

    // Separator
    let sep = GtkBox::new(Orientation::Horizontal, 0);
    sep.add_css_class("sep-line");
    p_part.append(&sep);

    // Current: [ bar ] + Legend
    let cur_row = GtkBox::new(Orientation::Horizontal, 10);
    let cur_tag = Label::new(Some("Current:"));
    cur_tag.set_xalign(0.0);
    cur_tag.add_css_class("bar-tag");
    let before_bar = GtkBox::new(Orientation::Horizontal, 3);
    before_bar.set_hexpand(true);
    before_bar.add_css_class("cal-bar");
    cur_row.append(&cur_tag);
    cur_row.append(&before_bar);
    p_part.append(&cur_row);

    let before_legend = GtkBox::new(Orientation::Horizontal, 16);
    before_legend.set_margin_start(66);
    p_part.append(&before_legend);

    // After: [ bar ] + Legend
    let aft_row = GtkBox::new(Orientation::Horizontal, 10);
    let aft_tag = Label::new(Some("After:"));
    aft_tag.set_xalign(0.0);
    aft_tag.add_css_class("bar-tag");
    let after_bar = GtkBox::new(Orientation::Horizontal, 3);
    after_bar.set_hexpand(true);
    after_bar.add_css_class("cal-bar");
    let efi_seg = GtkBox::new(Orientation::Horizontal, 0);
    efi_seg.add_css_class("cal-seg-efi");
    let swap_seg = GtkBox::new(Orientation::Horizontal, 0);
    swap_seg.add_css_class("cal-seg-swap");
    swap_seg.set_visible(false);
    let root_seg = GtkBox::new(Orientation::Horizontal, 0);
    root_seg.set_hexpand(true);
    root_seg.add_css_class("cal-seg-ext4");
    after_bar.append(&efi_seg);
    after_bar.append(&swap_seg);
    after_bar.append(&root_seg);
    aft_row.append(&aft_tag);
    aft_row.append(&after_bar);
    p_part.append(&aft_row);

    let after_legend = GtkBox::new(Orientation::Horizontal, 16);
    after_legend.set_margin_start(66);
    p_part.append(&after_legend);

    // Bootloader row (like Calamares "Boot loader location:")
    let bl_wrap = GtkBox::new(Orientation::Horizontal, 10);
    bl_wrap.set_margin_top(4);
    let bl_lbl = Label::new(Some("Bootloader:"));
    bl_lbl.add_css_class("legend-name");
    let bl_row = make_option_group(
        &[
            ("limine", "Limine (UEFI + BIOS)"),
            ("grub", "GRUB (UEFI)"),
            ("efistub", "EFI Stub"),
        ],
        "limine",
        Rc::clone(&sel_bl),
        None,
    );
    bl_wrap.append(&bl_lbl);
    bl_wrap.append(&bl_row);
    p_part.append(&bl_wrap);

    let pp_sp = GtkBox::new(Orientation::Vertical, 0);
    pp_sp.set_vexpand(true);
    p_part.append(&pp_sp);
    let pp_ft = GtkBox::new(Orientation::Horizontal, 10);
    pp_ft.set_halign(Align::End);
    let pp_back = Button::with_label("Back");
    pp_back.add_css_class("ghost-btn");
    let pp_next = Button::with_label("Next");
    pp_next.add_css_class("primary-btn");
    pp_next.set_sensitive(false);
    pp_ft.append(&pp_back);
    pp_ft.append(&pp_next);
    p_part.append(&pp_ft);

    let update_part_ui: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let sd = Rc::clone(&selected_disk);
        let sf = Rc::clone(&sel_fs);
        let ssw = Rc::clone(&sel_swap_mib);
        let bb = before_bar.clone();
        let blg = before_legend.clone();
        let alg = after_legend.clone();
        let rs = root_seg.clone();
        let ss = swap_seg.clone();
        let nb = pp_next.clone();

        *update_part_ui.borrow_mut() = Some(Box::new(move || {
            let disk_opt = sd.borrow().clone();
            while let Some(ch) = bb.first_child() {
                bb.remove(&ch);
            }
            while let Some(ch) = blg.first_child() {
                blg.remove(&ch);
            }
            while let Some(ch) = alg.first_child() {
                alg.remove(&ch);
            }

            if let Some(ref d) = disk_opt {
                if d.part_list.is_empty() {
                    let emp = GtkBox::new(Orientation::Horizontal, 0);
                    emp.set_hexpand(true);
                    emp.add_css_class("cal-seg-empty");
                    bb.append(&emp);
                    blg.append(&make_legend_item(
                        "dot-empty",
                        "Unallocated",
                        &format!("{:.1} GiB", d.size_gib),
                    ));
                } else {
                    for p in &d.part_list {
                        let seg = GtkBox::new(Orientation::Horizontal, 0);
                        seg.set_hexpand(true);
                        seg.add_css_class("cal-seg-existing");
                        bb.append(&seg);
                        blg.append(&make_legend_item("dot-existing", &p.name, &p.size_label));
                    }
                }
            } else {
                let emp = GtkBox::new(Orientation::Horizontal, 0);
                emp.set_hexpand(true);
                emp.add_css_class("cal-seg-empty");
                bb.append(&emp);
                blg.append(&make_legend_item("dot-empty", "No drive selected", ""));
            }

            let swap_mib: f64 = ssw.borrow().parse().unwrap_or(0.0);
            let fs_v = sf.borrow().clone();
            alg.append(&make_legend_item("dot-efi", "EFI (/boot)", "512 MiB FAT32"));
            if swap_mib > 0.0 {
                ss.set_visible(true);
                alg.append(&make_legend_item(
                    "dot-swap",
                    "Swap",
                    &format!("{:.0} GiB swap", swap_mib / 1024.0),
                ));
            } else {
                ss.set_visible(false);
            }
            let used_gib = 0.5 + (swap_mib / 1024.0);
            let size_txt = disk_opt
                .as_ref()
                .map(|d| format!("{:.1} GiB", (d.size_gib - used_gib).max(0.5)))
                .unwrap_or_else(|| "Root".into());

            rs.remove_css_class("cal-seg-ext4");
            rs.remove_css_class("cal-seg-btrfs");
            if fs_v == "btrfs" {
                rs.add_css_class("cal-seg-btrfs");
                alg.append(&make_legend_item(
                    "dot-btrfs",
                    "SlickOS (/)",
                    &format!("{size_txt} btrfs (@, @home)"),
                ));
            } else {
                rs.add_css_class("cal-seg-ext4");
                alg.append(&make_legend_item("dot-ext4", "SlickOS (/)", &format!("{size_txt} ext4")));
            }
            nb.set_sensitive(disk_opt.is_some());
        }));
    }

    let trigger_part_ui = {
        let up = Rc::clone(&update_part_ui);
        Rc::new(Box::new(move || {
            if let Some(ref f) = *up.borrow() {
                f();
            }
        }) as Box<dyn Fn()>)
    };

    // Wire Erase / Manual method buttons
    let open_manual_cb: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let eb = erase_btn.clone();
        let mb = manual_btn.clone();
        let eo = erase_opts.clone();
        let spm = Rc::clone(&sel_part_mode);
        let up = Rc::clone(&trigger_part_ui);
        erase_btn.connect_clicked(move |_| {
            *spm.borrow_mut() = "auto".into();
            eb.add_css_class("selected");
            mb.remove_css_class("selected");
            eo.set_visible(true);
            up();
        });
    }
    {
        let eb = erase_btn.clone();
        let mb = manual_btn.clone();
        let spm = Rc::clone(&sel_part_mode);
        let omc = Rc::clone(&open_manual_cb);
        manual_btn.connect_clicked(move |_| {
            *spm.borrow_mut() = "manual".into();
            mb.add_css_class("selected");
            eb.remove_css_class("selected");
            if let Some(ref f) = *omc.borrow() {
                f();
            }
        });
    }

    let swap_row = {
        let up = Rc::clone(&trigger_part_ui);
        make_option_group(
            &[("0", "None"), ("2048", "2G"), ("4096", "4G"), ("8192", "8G")],
            "0",
            Rc::clone(&sel_swap_mib),
            Some(Box::new(move |_| up())),
        )
    };
    swap_col.append(&swap_row);

    let fs_row = {
        let up = Rc::clone(&trigger_part_ui);
        make_option_group(
            &[("ext4", "ext4"), ("btrfs", "btrfs (zstd)")],
            "ext4",
            Rc::clone(&sel_fs),
            Some(Box::new(move |_| up())),
        )
    };
    fs_col.append(&fs_row);

    // Step 4b: Calamares-style Manual Partitioning Editor
    let p_manual = GtkBox::new(Orientation::Vertical, 10);
    p_manual.add_css_class("content-pane");

    let pm_top = GtkBox::new(Orientation::Horizontal, 10);
    let pm_dev_lbl = Label::new(Some("Storage device:"));
    pm_dev_lbl.add_css_class("legend-name");
    let pm_dev_val = Label::new(Some(""));
    pm_dev_val.set_xalign(0.0);
    pm_dev_val.set_hexpand(true);
    pm_dev_val.add_css_class("disk-path");
    let pm_revert_btn = Button::with_label("Revert All Changes");
    pm_revert_btn.add_css_class("rescan-btn");
    pm_top.append(&pm_dev_lbl);
    pm_top.append(&pm_dev_val);
    pm_top.append(&pm_revert_btn);
    p_manual.append(&pm_top);

    let pm_bar = GtkBox::new(Orientation::Horizontal, 3);
    pm_bar.add_css_class("cal-bar");
    p_manual.append(&pm_bar);

    let pm_legend = GtkBox::new(Orientation::Horizontal, 14);
    p_manual.append(&pm_legend);

    let pm_table_box = GtkBox::new(Orientation::Vertical, 2);
    pm_table_box.add_css_class("cal-table-box");
    pm_table_box.set_vexpand(true);

    let hdr_row = GtkBox::new(Orientation::Horizontal, 8);
    hdr_row.add_css_class("cal-table-hdr");
    let h_name = Label::new(Some("Name"));
    h_name.set_xalign(0.0);
    h_name.set_hexpand(true);
    let h_fs = Label::new(Some("File System"));
    h_fs.set_xalign(0.0);
    h_fs.set_size_request(110, -1);
    let h_mnt = Label::new(Some("Mount Point"));
    h_mnt.set_xalign(0.0);
    h_mnt.set_size_request(100, -1);
    let h_sz = Label::new(Some("Size"));
    h_sz.set_xalign(1.0);
    h_sz.set_size_request(90, -1);
    hdr_row.append(&h_name);
    hdr_row.append(&h_fs);
    hdr_row.append(&h_mnt);
    hdr_row.append(&h_sz);
    pm_table_box.append(&hdr_row);

    let pm_rows_box = GtkBox::new(Orientation::Vertical, 2);
    let pm_scroll = ScrolledWindow::builder()
        .vexpand(true)
        .min_content_height((mon_h * 28 / 100).clamp(180, 360))
        .child(&pm_rows_box)
        .build();
    pm_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    pm_scroll.add_css_class("clean-scroll");
    pm_table_box.append(&pm_scroll);
    p_manual.append(&pm_table_box);

    let pm_actions = GtkBox::new(Orientation::Horizontal, 8);
    let pm_new_tbl_btn = Button::with_label("New Partition Table");
    pm_new_tbl_btn.add_css_class("ghost-btn");
    let pm_act_spacer = GtkBox::new(Orientation::Horizontal, 0);
    pm_act_spacer.set_hexpand(true);
    let pm_create_btn = Button::with_label("Create");
    pm_create_btn.add_css_class("ghost-btn");
    let pm_edit_btn = Button::with_label("Edit");
    pm_edit_btn.add_css_class("ghost-btn");
    let pm_del_btn = Button::with_label("Delete");
    pm_del_btn.add_css_class("ghost-btn");
    pm_actions.append(&pm_new_tbl_btn);
    pm_actions.append(&pm_act_spacer);
    pm_actions.append(&pm_create_btn);
    pm_actions.append(&pm_edit_btn);
    pm_actions.append(&pm_del_btn);
    p_manual.append(&pm_actions);

    let pm_ft = GtkBox::new(Orientation::Horizontal, 10);
    let pm_hint = Label::new(Some("Assign /boot (FAT32) and / (ext4 or btrfs) to continue."));
    pm_hint.set_xalign(0.0);
    pm_hint.set_hexpand(true);
    pm_hint.add_css_class("legend-sub");
    let pm_back = Button::with_label("Back");
    pm_back.add_css_class("ghost-btn");
    let pm_next = Button::with_label("Next");
    pm_next.add_css_class("primary-btn");
    pm_next.set_sensitive(false);
    pm_ft.append(&pm_hint);
    pm_ft.append(&pm_back);
    pm_ft.append(&pm_next);
    p_manual.append(&pm_ft);

    let staged_parts: Rc<RefCell<Vec<StagedPart>>> = Rc::new(RefCell::new(Vec::new()));
    let staged_sel: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
    let staged_modified: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));

    let render_manual_table: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let st_parts = Rc::clone(&staged_parts);
        let st_sel = Rc::clone(&staged_sel);
        let bar = pm_bar.clone();
        let leg = pm_legend.clone();
        let rbox = pm_rows_box.clone();
        let cb = pm_create_btn.clone();
        let eb = pm_edit_btn.clone();
        let db = pm_del_btn.clone();
        let nb = pm_next.clone();
        let rmt_self = Rc::clone(&render_manual_table);

        *render_manual_table.borrow_mut() = Some(Box::new(move || {
            while let Some(ch) = bar.first_child() {
                bar.remove(&ch);
            }
            while let Some(ch) = leg.first_child() {
                leg.remove(&ch);
            }
            while let Some(ch) = rbox.first_child() {
                rbox.remove(&ch);
            }

            let items = st_parts.borrow().clone();
            let sel_idx = *st_sel.borrow();
            let mut has_boot = false;
            let mut has_root = false;

            for (idx, p) in items.iter().enumerate() {
                if p.mount == "/boot" {
                    has_boot = true;
                }
                if p.mount == "/" {
                    has_root = true;
                }

                let (seg_cls, dot_cls) = if p.is_free {
                    ("cal-seg-empty", "dot-empty")
                } else if p.fs == "FAT32" || p.mount == "/boot" {
                    ("cal-seg-efi", "dot-efi")
                } else if p.fs == "linuxswap" || p.mount == "swap" {
                    ("cal-seg-swap", "dot-swap")
                } else if p.fs == "btrfs" {
                    ("cal-seg-btrfs", "dot-btrfs")
                } else if p.fs == "ext4" {
                    ("cal-seg-ext4", "dot-ext4")
                } else {
                    ("cal-seg-existing", "dot-existing")
                };

                let seg = GtkBox::new(Orientation::Horizontal, 0);
                seg.set_hexpand(true);
                seg.add_css_class(seg_cls);
                bar.append(&seg);

                let sz_str = if p.size_mib >= 1024 {
                    format!("{:.2} GiB", p.size_mib as f64 / 1024.0)
                } else {
                    format!("{} MiB", p.size_mib)
                };

                if leg.observe_children().n_items() < 5 {
                    leg.append(&make_legend_item(dot_cls, &p.dev_label, &format!("{sz_str} {}", p.fs)));
                }

                let row_btn = Button::new();
                row_btn.add_css_class("cal-table-row");
                if sel_idx == Some(idx) {
                    row_btn.add_css_class("selected");
                }
                let hbox = GtkBox::new(Orientation::Horizontal, 8);
                let dot = GtkBox::new(Orientation::Vertical, 0);
                dot.add_css_class("legend-dot");
                dot.add_css_class(dot_cls);
                dot.set_valign(Align::Center);
                let l_name = Label::new(Some(&p.dev_label));
                l_name.set_xalign(0.0);
                l_name.set_hexpand(true);
                let l_fs = Label::new(Some(&p.fs));
                l_fs.set_xalign(0.0);
                l_fs.set_size_request(110, -1);
                let mnt_disp = if p.mount.is_empty() { "—" } else { &p.mount };
                let l_mnt = Label::new(Some(mnt_disp));
                l_mnt.set_xalign(0.0);
                l_mnt.set_size_request(100, -1);
                let l_sz = Label::new(Some(&sz_str));
                l_sz.set_xalign(1.0);
                l_sz.set_size_request(90, -1);
                hbox.append(&dot);
                hbox.append(&l_name);
                hbox.append(&l_fs);
                hbox.append(&l_mnt);
                hbox.append(&l_sz);
                row_btn.set_child(Some(&hbox));

                let st_sel_c = Rc::clone(&st_sel);
                let rmt_c = Rc::clone(&rmt_self);
                row_btn.connect_clicked(move |_| {
                    *st_sel_c.borrow_mut() = Some(idx);
                    if let Some(ref f) = *rmt_c.borrow() {
                        f();
                    }
                });
                rbox.append(&row_btn);
            }

            if let Some(si) = sel_idx.and_then(|i| items.get(i)) {
                cb.set_sensitive(si.is_free);
                eb.set_sensitive(!si.is_free);
                db.set_sensitive(!si.is_free);
            } else {
                cb.set_sensitive(false);
                eb.set_sensitive(false);
                db.set_sensitive(false);
            }
            nb.set_sensitive(has_boot && has_root);
        }));
    }

    let load_manual_from_disk: Rc<Box<dyn Fn()>> = {
        let sd = Rc::clone(&selected_disk);
        let pdv = pm_dev_val.clone();
        let st_parts = Rc::clone(&staged_parts);
        let st_sel = Rc::clone(&staged_sel);
        let st_mod = Rc::clone(&staged_modified);
        let rmt = Rc::clone(&render_manual_table);
        Rc::new(Box::new(move || {
            let mut list = Vec::new();
            if let Some(ref d) = *sd.borrow() {
                pdv.set_text(&format!("{} - {:.1} GiB ({})", d.model, d.size_gib, d.path));
                if d.part_list.is_empty() {
                    list.push(StagedPart {
                        dev_label: "Free Space".into(),
                        is_free: true,
                        size_mib: ((d.size_gib * 1024.0) as u64).max(512),
                        fs: "unallocated".into(),
                        mount: String::new(),
                        format: false,
                    });
                } else {
                    for p in &d.part_list {
                        list.push(StagedPart {
                            dev_label: p.path.clone(),
                            is_free: false,
                            size_mib: p.size_mib,
                            fs: "unknown".into(),
                            mount: String::new(),
                            format: true,
                        });
                    }
                }
            }
            *st_parts.borrow_mut() = list;
            *st_sel.borrow_mut() = Some(0);
            *st_mod.borrow_mut() = false;
            if let Some(ref f) = *rmt.borrow() {
                f();
            }
        }))
    };

    {
        let lmd = Rc::clone(&load_manual_from_disk);
        pm_revert_btn.connect_clicked(move |_| lmd());
    }
    {
        let sd = Rc::clone(&selected_disk);
        let st_parts = Rc::clone(&staged_parts);
        let st_sel = Rc::clone(&staged_sel);
        let st_mod = Rc::clone(&staged_modified);
        let rmt = Rc::clone(&render_manual_table);
        pm_new_tbl_btn.connect_clicked(move |_| {
            let total_mib = sd
                .borrow()
                .as_ref()
                .map(|d| ((d.size_gib * 1024.0) as u64).max(512))
                .unwrap_or(10240);
            *st_parts.borrow_mut() = vec![StagedPart {
                dev_label: "Free Space".into(),
                is_free: true,
                size_mib: total_mib,
                fs: "unallocated".into(),
                mount: String::new(),
                format: false,
            }];
            *st_sel.borrow_mut() = Some(0);
            *st_mod.borrow_mut() = true;
            if let Some(ref f) = *rmt.borrow() {
                f();
            }
        });
    }
    {
        let st_parts = Rc::clone(&staged_parts);
        let st_sel = Rc::clone(&staged_sel);
        let st_mod = Rc::clone(&staged_modified);
        let rmt = Rc::clone(&render_manual_table);
        pm_del_btn.connect_clicked(move |_| {
            let Some(idx) = *st_sel.borrow() else {
                return;
            };
            let mut items = st_parts.borrow().clone();
            if idx < items.len() && !items[idx].is_free {
                items[idx] = StagedPart {
                    dev_label: "Free Space".into(),
                    is_free: true,
                    size_mib: items[idx].size_mib,
                    fs: "unallocated".into(),
                    mount: String::new(),
                    format: false,
                };
                let mut merged: Vec<StagedPart> = Vec::new();
                for item in items {
                    if item.is_free {
                        if let Some(last) = merged.last_mut() {
                            if last.is_free {
                                last.size_mib += item.size_mib;
                                continue;
                            }
                        }
                    }
                    merged.push(item);
                }
                *st_parts.borrow_mut() = merged;
                *st_mod.borrow_mut() = true;
                if let Some(ref f) = *rmt.borrow() {
                    f();
                }
            }
        });
    }

    // Create / Edit Partition Modal Dialog
    let open_part_modal = {
        let win_c = win.clone();
        let st_parts = Rc::clone(&staged_parts);
        let st_sel = Rc::clone(&staged_sel);
        let st_mod = Rc::clone(&staged_modified);
        let rmt = Rc::clone(&render_manual_table);
        Rc::new(move |is_create: bool| {
            let Some(idx) = *st_sel.borrow() else {
                return;
            };
            let items = st_parts.borrow().clone();
            let Some(cur) = items.get(idx).cloned() else {
                return;
            };
            let dlg = gtk4::Window::builder()
                .transient_for(&win_c)
                .modal(true)
                .title(if is_create { "Create Partition" } else { "Edit Partition" })
                .default_width(400)
                .resizable(false)
                .build();
            dlg.add_css_class("installer-win");

            let box_v = GtkBox::new(Orientation::Vertical, 10);
            box_v.set_margin_top(18);
            box_v.set_margin_bottom(18);
            box_v.set_margin_start(18);
            box_v.set_margin_end(18);

            let sz_lbl = Label::new(Some(&format!("SIZE IN MiB (Max: {} MiB)", cur.size_mib)));
            sz_lbl.set_xalign(0.0);
            sz_lbl.add_css_class("section-label");
            let def_sz = if is_create && cur.size_mib > 1024 && !items.iter().any(|p| p.mount == "/boot") {
                512
            } else {
                cur.size_mib
            };
            let sz_entry = Entry::builder().text(&def_sz.to_string()).build();
            sz_entry.add_css_class("input-entry");
            sz_entry.set_sensitive(is_create);

            let fs_sel = Rc::new(RefCell::new(if is_create {
                if def_sz == 512 { "FAT32".into() } else { "ext4".into() }
            } else if cur.fs == "unknown" {
                "ext4".into()
            } else {
                cur.fs.clone()
            }));
            let mnt_sel = Rc::new(RefCell::new(if is_create {
                if def_sz == 512 { "/boot".into() } else { "/".into() }
            } else {
                cur.mount.clone()
            }));
            let fmt_sel = Rc::new(RefCell::new(if cur.format {
                "yes".to_string()
            } else {
                "no".to_string()
            }));

            let fs_l = Label::new(Some("FILE SYSTEM"));
            fs_l.set_xalign(0.0);
            fs_l.add_css_class("section-label");
            let fs_opts = make_option_group(
                &[("FAT32", "FAT32"), ("ext4", "ext4"), ("btrfs", "btrfs"), ("linuxswap", "linuxswap")],
                &fs_sel.borrow().clone(),
                Rc::clone(&fs_sel),
                None,
            );

            let mnt_l = Label::new(Some("MOUNT POINT"));
            mnt_l.set_xalign(0.0);
            mnt_l.add_css_class("section-label");
            let mnt_opts = make_option_group(
                &[("", "(none)"), ("/boot", "/boot"), ("/", "/"), ("swap", "swap")],
                &mnt_sel.borrow().clone(),
                Rc::clone(&mnt_sel),
                None,
            );

            box_v.append(&sz_lbl);
            box_v.append(&sz_entry);
            box_v.append(&fs_l);
            box_v.append(&fs_opts);
            box_v.append(&mnt_l);
            box_v.append(&mnt_opts);

            if !is_create {
                let fmt_l = Label::new(Some("ACTION"));
                fmt_l.set_xalign(0.0);
                fmt_l.add_css_class("section-label");
                let fmt_opts = make_option_group(
                    &[("yes", "Format"), ("no", "Keep Existing")],
                    &fmt_sel.borrow().clone(),
                    Rc::clone(&fmt_sel),
                    None,
                );
                box_v.append(&fmt_l);
                box_v.append(&fmt_opts);
            }

            let btn_row = GtkBox::new(Orientation::Horizontal, 8);
            btn_row.set_halign(Align::End);
            btn_row.set_margin_top(6);
            let cancel_b = Button::with_label("Cancel");
            cancel_b.add_css_class("ghost-btn");
            let ok_b = Button::with_label("OK");
            ok_b.add_css_class("primary-btn");
            btn_row.append(&cancel_b);
            btn_row.append(&ok_b);
            box_v.append(&btn_row);

            dlg.set_child(Some(&box_v));
            {
                let d = dlg.clone();
                cancel_b.connect_clicked(move |_| d.close());
            }
            {
                let d = dlg.clone();
                let st_p = Rc::clone(&st_parts);
                let st_s = Rc::clone(&st_sel);
                let st_m = Rc::clone(&st_mod);
                let rmt_c = Rc::clone(&rmt);
                let fs_c = Rc::clone(&fs_sel);
                let mnt_c = Rc::clone(&mnt_sel);
                let fmt_c = Rc::clone(&fmt_sel);
                let sze = sz_entry.clone();
                ok_b.connect_clicked(move |_| {
                    let mut list = st_p.borrow().clone();
                    let fs_v = fs_c.borrow().clone();
                    let mnt_v = mnt_c.borrow().clone();
                    let fmt_v = *fmt_c.borrow() == "yes";
                    if !mnt_v.is_empty() {
                        for p in &mut list {
                            if p.mount == mnt_v {
                                p.mount.clear();
                            }
                        }
                    }
                    if is_create {
                        let req_sz: u64 = sze.text().trim().parse().unwrap_or(cur.size_mib);
                        let sz = req_sz.clamp(32, cur.size_mib);
                        let rem = cur.size_mib.saturating_sub(sz);
                        let new_part = StagedPart {
                            dev_label: format!("New ({fs_v})"),
                            is_free: false,
                            size_mib: sz,
                            fs: fs_v,
                            mount: mnt_v,
                            format: true,
                        };
                        list[idx] = new_part;
                        if rem >= 32 {
                            list.insert(
                                idx + 1,
                                StagedPart {
                                    dev_label: "Free Space".into(),
                                    is_free: true,
                                    size_mib: rem,
                                    fs: "unallocated".into(),
                                    mount: String::new(),
                                    format: false,
                                },
                            );
                        }
                        *st_m.borrow_mut() = true;
                    } else if let Some(slot) = list.get_mut(idx) {
                        slot.fs = fs_v;
                        slot.mount = mnt_v;
                        slot.format = fmt_v;
                    }
                    let next_sel = if is_create && list.get(idx + 1).map(|p| p.is_free).unwrap_or(false) {
                        idx + 1
                    } else {
                        idx
                    };
                    *st_p.borrow_mut() = list;
                    *st_s.borrow_mut() = Some(next_sel);
                    if let Some(ref f) = *rmt_c.borrow() {
                        f();
                    }
                    d.close();
                });
            }
            dlg.present();
        })
    };

    {
        let opm = Rc::clone(&open_part_modal);
        pm_create_btn.connect_clicked(move |_| opm(true));
    }
    {
        let opm = Rc::clone(&open_part_modal);
        pm_edit_btn.connect_clicked(move |_| opm(false));
    }

    let refresh_disks: Rc<Box<dyn Fn()>> = {
        let dl_rc = Rc::clone(&disk_list_rc);
        let dd = disk_dropdown.clone();
        let sd = Rc::clone(&selected_disk);
        let eh = empty_hint.clone();
        let up = Rc::clone(&trigger_part_ui);
        Rc::new(Box::new(move || {
            let disks = detect_disks();
            let labels: Vec<String> = disks
                .iter()
                .map(|d| format!("{} - {:.1} GiB ({})", d.model, d.size_gib, d.path))
                .collect();
            let str_refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let model = StringList::new(&str_refs);
            dd.set_model(Some(&model));
            let first = disks.first().cloned();
            eh.set_visible(disks.is_empty());
            *dl_rc.borrow_mut() = disks;
            *sd.borrow_mut() = first;
            if !str_refs.is_empty() {
                dd.set_selected(0);
            }
            up();
        }))
    };

    {
        let dl_rc = Rc::clone(&disk_list_rc);
        let sd = Rc::clone(&selected_disk);
        let mep = Rc::clone(&man_efi_path);
        let mrp = Rc::clone(&man_root_path);
        let msp = Rc::clone(&man_swap_path);
        let up = Rc::clone(&trigger_part_ui);
        disk_dropdown.connect_selected_notify(move |dd| {
            let idx = dd.selected() as usize;
            let picked = dl_rc.borrow().get(idx).cloned();
            *sd.borrow_mut() = picked;
            mep.borrow_mut().clear();
            mrp.borrow_mut().clear();
            msp.borrow_mut().clear();
            up();
        });
    }
    refresh_disks();

    // Step 5: Users
    let p_user = GtkBox::new(Orientation::Vertical, 10);
    p_user.add_css_class("content-pane");
    let pu_t = Label::new(Some("Users"));
    pu_t.set_xalign(0.0);
    pu_t.add_css_class("page-title");
    let pu_s = Label::new(Some("Create your user account and choose a name for this computer."));
    pu_s.set_xalign(0.0);
    pu_s.add_css_class("page-subtitle");
    p_user.append(&pu_t);
    p_user.append(&pu_s);

    let user_lbl = Label::new(Some("USERNAME"));
    user_lbl.set_xalign(0.0);
    user_lbl.add_css_class("section-label");
    let user_entry = Entry::builder().text("slick").placeholder_text("slick").build();
    user_entry.add_css_class("input-entry");

    let host_lbl = Label::new(Some("HOSTNAME"));
    host_lbl.set_xalign(0.0);
    host_lbl.add_css_class("section-label");
    let host_entry = Entry::builder().text("slickos").placeholder_text("slickos").build();
    host_entry.add_css_class("input-entry");

    let pw_lbl = Label::new(Some("PASSWORD (OPTIONAL)"));
    pw_lbl.set_xalign(0.0);
    pw_lbl.add_css_class("section-label");
    let pw_entry = Entry::builder()
        .placeholder_text("Leave blank for no password")
        .visibility(false)
        .build();
    pw_entry.add_css_class("input-entry");

    let pw2_entry = Entry::builder()
        .placeholder_text("Confirm password")
        .visibility(false)
        .build();
    pw2_entry.add_css_class("input-entry");

    let acct_err = Label::new(Some(""));
    acct_err.set_xalign(0.0);
    acct_err.add_css_class("warn-hint");
    acct_err.set_visible(false);

    p_user.append(&user_lbl);
    p_user.append(&user_entry);
    p_user.append(&host_lbl);
    p_user.append(&host_entry);
    p_user.append(&pw_lbl);
    p_user.append(&pw_entry);
    p_user.append(&pw2_entry);
    p_user.append(&acct_err);

    let pu_sp = GtkBox::new(Orientation::Vertical, 0);
    pu_sp.set_vexpand(true);
    p_user.append(&pu_sp);
    let pu_ft = GtkBox::new(Orientation::Horizontal, 10);
    pu_ft.set_halign(Align::End);
    let pu_back = Button::with_label("Back");
    pu_back.add_css_class("ghost-btn");
    let pu_next = Button::with_label("Next");
    pu_next.add_css_class("primary-btn");
    pu_ft.append(&pu_back);
    pu_ft.append(&pu_next);
    p_user.append(&pu_ft);

    // Step 6: Summary
    let p_sum = GtkBox::new(Orientation::Vertical, 12);
    p_sum.add_css_class("content-pane");
    let ps_t = Label::new(Some("Summary"));
    ps_t.set_xalign(0.0);
    ps_t.add_css_class("page-title");
    let ps_s = Label::new(Some("Look over your choices before installing SlickOS."));
    ps_s.set_xalign(0.0);
    ps_s.add_css_class("page-subtitle");
    p_sum.append(&ps_t);
    p_sum.append(&ps_s);

    let sum_card = GtkBox::new(Orientation::Vertical, 6);
    sum_card.add_css_class("confirm-card");
    let sum_loc = Label::new(None);
    sum_loc.set_xalign(0.0);
    sum_loc.add_css_class("disk-meta");
    let sum_kb = Label::new(None);
    sum_kb.set_xalign(0.0);
    sum_kb.add_css_class("disk-meta");
    let sum_part = Label::new(None);
    sum_part.set_xalign(0.0);
    sum_part.add_css_class("disk-path");
    let sum_bl = Label::new(None);
    sum_bl.set_xalign(0.0);
    sum_bl.add_css_class("disk-meta");
    let sum_user = Label::new(None);
    sum_user.set_xalign(0.0);
    sum_user.add_css_class("disk-meta");
    for l in [&sum_part, &sum_bl, &sum_user, &sum_loc, &sum_kb] {
        sum_card.append(l);
    }
    p_sum.append(&sum_card);

    let warn_box = GtkBox::new(Orientation::Vertical, 0);
    warn_box.add_css_class("confirm-warn-box");
    let warn_lbl = Label::new(None);
    warn_lbl.set_xalign(0.0);
    warn_lbl.set_wrap(true);
    warn_box.append(&warn_lbl);
    p_sum.append(&warn_box);

    let ps_sp = GtkBox::new(Orientation::Vertical, 0);
    ps_sp.set_vexpand(true);
    p_sum.append(&ps_sp);
    let ps_ft = GtkBox::new(Orientation::Horizontal, 10);
    ps_ft.set_halign(Align::End);
    let ps_back = Button::with_label("Back");
    ps_back.add_css_class("ghost-btn");
    let install_btn = Button::with_label("Install");
    install_btn.add_css_class("danger-btn");
    ps_ft.append(&ps_back);
    ps_ft.append(&install_btn);
    p_sum.append(&ps_ft);

    // Step 7: Install
    let p_inst = GtkBox::new(Orientation::Vertical, 10);
    p_inst.add_css_class("content-pane");
    let pi_t = Label::new(Some("Installing SlickOS"));
    pi_t.set_xalign(0.0);
    pi_t.add_css_class("page-title");
    let prog_status = Label::new(Some("Preparing installer..."));
    prog_status.set_xalign(0.0);
    prog_status.add_css_class("page-subtitle");
    let prog_bar = ProgressBar::new();
    prog_bar.add_css_class("install-progress");
    prog_bar.set_fraction(0.05);

    let log_view = TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .build();
    log_view.add_css_class("log-view");
    let log_scroll = ScrolledWindow::builder()
        .vexpand(true)
        .child(&log_view)
        .build();
    log_scroll.add_css_class("log-scroll");

    p_inst.append(&pi_t);
    p_inst.append(&prog_status);
    p_inst.append(&prog_bar);
    p_inst.append(&log_scroll);

    // Done
    let p_done = GtkBox::new(Orientation::Vertical, 14);
    p_done.add_css_class("content-pane");
    p_done.set_valign(Align::Center);
    p_done.set_halign(Align::Center);
    let done_badge = Label::new(Some("✓"));
    done_badge.add_css_class("done-badge");
    done_badge.set_halign(Align::Center);
    done_badge.set_valign(Align::Center);
    let done_title = Label::new(Some("All Done"));
    done_title.add_css_class("page-title");
    let done_sub = Label::new(Some("SlickOS has been installed. You can now restart your computer."));
    done_sub.add_css_class("page-subtitle");
    done_sub.set_wrap(true);
    done_sub.set_justify(gtk4::Justification::Center);

    let done_btns = GtkBox::new(Orientation::Horizontal, 10);
    done_btns.set_halign(Align::Center);
    let reboot_btn = Button::with_label("Restart Now");
    reboot_btn.add_css_class("primary-btn");
    let close_btn = Button::with_label("Done");
    close_btn.add_css_class("ghost-btn");
    done_btns.append(&reboot_btn);
    done_btns.append(&close_btn);

    p_done.append(&done_badge);
    p_done.append(&done_title);
    p_done.append(&done_sub);
    p_done.append(&done_btns);

    stack.add_named(&p_welcome, Some("welcome"));
    stack.add_named(&p_loc, Some("location"));
    stack.add_named(&p_kb, Some("keyboard"));
    stack.add_named(&p_part, Some("partitions"));
    stack.add_named(&p_manual, Some("manual_part"));
    stack.add_named(&p_user, Some("users"));
    stack.add_named(&p_sum, Some("summary"));
    stack.add_named(&p_inst, Some("install"));
    stack.add_named(&p_done, Some("done"));
    stack.set_visible_child_name("welcome");

    right_pane.append(&stack);
    root.append(&sidebar);
    root.append(&right_pane);
    win.set_child(Some(&root));

    // Navigation wiring
    {
        let rd = Rc::clone(&refresh_disks);
        rescan_btn.connect_clicked(move |_| rd());
    }
    {
        let win_w = win.downgrade();
        close_btn.connect_clicked(move |_| {
            if let Some(w) = win_w.upgrade() {
                w.close();
            }
        });
    }
    reboot_btn.connect_clicked(|_| {
        let _ = Command::new("doas").arg("/sbin/reboot").spawn();
    });

    let go = |st: &Stack, steps_rc: &Rc<Vec<StepIndicator>>, idx: usize, name: &str| {
        set_step_state(steps_rc, idx, false);
        st.set_visible_child_name(name);
    };

    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        pw_next.connect_clicked(move |_| go(&st, &sr, 1, "location"));
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        pl_back.connect_clicked(move |_| go(&st, &sr, 0, "welcome"));
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        pl_next.connect_clicked(move |_| go(&st, &sr, 2, "keyboard"));
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        pk_back.connect_clicked(move |_| go(&st, &sr, 1, "location"));
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        pk_next.connect_clicked(move |_| go(&st, &sr, 3, "partitions"));
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        pp_back.connect_clicked(move |_| go(&st, &sr, 2, "keyboard"));
    }
    {
        let st = stack.clone();
        let lmd = Rc::clone(&load_manual_from_disk);
        *open_manual_cb.borrow_mut() = Some(Box::new(move || {
            lmd();
            st.set_visible_child_name("manual_part");
        }));
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        let spm = Rc::clone(&sel_part_mode);
        let lmd = Rc::clone(&load_manual_from_disk);
        pp_next.connect_clicked(move |_| {
            if *spm.borrow() == "manual" {
                lmd();
                st.set_visible_child_name("manual_part");
            } else {
                go(&st, &sr, 4, "users");
            }
        });
    }
    {
        let st = stack.clone();
        let eb = erase_btn.clone();
        let mb = manual_btn.clone();
        let eo = erase_opts.clone();
        let spm = Rc::clone(&sel_part_mode);
        pm_back.connect_clicked(move |_| {
            *spm.borrow_mut() = "auto".into();
            eb.add_css_class("selected");
            mb.remove_css_class("selected");
            eo.set_visible(true);
            st.set_visible_child_name("partitions");
        });
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        let sd = Rc::clone(&selected_disk);
        let st_parts = Rc::clone(&staged_parts);
        let st_mod = Rc::clone(&staged_modified);
        let mep = Rc::clone(&man_efi_path);
        let mrp = Rc::clone(&man_root_path);
        let msp = Rc::clone(&man_swap_path);
        let sf = Rc::clone(&sel_fs);
        let sfe = Rc::clone(&sel_format_efi);
        let sla = Rc::clone(&staged_layout_arg);
        pm_next.connect_clicked(move |_| {
            let Some(disk) = sd.borrow().clone() else {
                return;
            };
            let items: Vec<StagedPart> = st_parts
                .borrow()
                .iter()
                .filter(|p| !p.is_free)
                .cloned()
                .collect();
            let prefix = if disk.path.ends_with(|c: char| c.is_ascii_digit()) {
                format!("{}p", disk.path)
            } else {
                disk.path.clone()
            };
            mep.borrow_mut().clear();
            mrp.borrow_mut().clear();
            msp.borrow_mut().clear();

            let mut layout_specs = Vec::new();
            for (idx, p) in items.iter().enumerate() {
                let p_path = if *st_mod.borrow() {
                    format!("{prefix}{}", idx + 1)
                } else {
                    p.dev_label.clone()
                };
                let role = if p.mount == "/boot" {
                    *mep.borrow_mut() = p_path;
                    *sfe.borrow_mut() = if p.format { "yes".into() } else { "no".into() };
                    "efi"
                } else if p.mount == "/" {
                    *mrp.borrow_mut() = p_path;
                    *sf.borrow_mut() = if p.fs == "btrfs" { "btrfs".into() } else { "ext4".into() };
                    "root"
                } else if p.mount == "swap" || p.fs == "linuxswap" {
                    *msp.borrow_mut() = p_path;
                    "swap"
                } else {
                    "data"
                };
                let sz = if idx + 1 == items.len() && !st_parts.borrow().last().map(|l| l.is_free).unwrap_or(false) {
                    0
                } else {
                    p.size_mib
                };
                layout_specs.push(format!("{role}:{sz}"));
            }
            if *st_mod.borrow() && !layout_specs.is_empty() {
                *sla.borrow_mut() = Some(layout_specs.join(","));
            } else {
                *sla.borrow_mut() = None;
            }
            go(&st, &sr, 4, "users");
        });
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        let spm = Rc::clone(&sel_part_mode);
        pu_back.connect_clicked(move |_| {
            if *spm.borrow() == "manual" {
                st.set_visible_child_name("manual_part");
            } else {
                go(&st, &sr, 3, "partitions");
            }
        });
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        let ue = user_entry.clone();
        let pwe = pw_entry.clone();
        let pw2e = pw2_entry.clone();
        let err_l = acct_err.clone();
        let sd = Rc::clone(&selected_disk);
        let tz = Rc::clone(&sel_tz);
        let kb = Rc::clone(&sel_keymap);
        let th = Rc::clone(&sel_theme);
        let sf = Rc::clone(&sel_fs);
        let sb = Rc::clone(&sel_bl);
        let spm = Rc::clone(&sel_part_mode);
        let ssw = Rc::clone(&sel_swap_mib);
        let sfe = Rc::clone(&sel_format_efi);
        let mee = Rc::clone(&man_efi_path);
        let mre = Rc::clone(&man_root_path);
        let mse = Rc::clone(&man_swap_path);
        let he = host_entry.clone();
        let sl = sum_loc.clone();
        let sk = sum_kb.clone();
        let sp = sum_part.clone();
        let sbl = sum_bl.clone();
        let su = sum_user.clone();
        let wl = warn_lbl.clone();

        pu_next.connect_clicked(move |_| {
            let u = ue.text().trim().to_string();
            let valid_user = !u.is_empty()
                && u.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
            if !valid_user {
                err_l.set_text("Username must use lowercase letters, digits, '-' or '_'.");
                err_l.set_visible(true);
                return;
            }
            if pwe.text() != pw2e.text() {
                err_l.set_text("Passwords do not match.");
                err_l.set_visible(true);
                return;
            }
            err_l.set_visible(false);

            let host = {
                let h = he.text().trim().to_string();
                if h.is_empty() { "slickos".to_string() } else { h }
            };
            let pw_state = if pwe.text().is_empty() { "no password" } else { "password set" };
            let mode = spm.borrow().clone();
            if mode == "manual" {
                let efi_p = mee.borrow().clone();
                let root_p = mre.borrow().clone();
                let swap_p = mse.borrow().clone();
                let swap_txt = if swap_p.is_empty() { String::new() } else { format!(" + Swap {swap_p}") };
                let efi_act = if *sfe.borrow() == "no" { "keep EFI" } else { "format EFI" };
                sp.set_text(&format!(
                    "Manual Partitions: {efi_p} ({efi_act}) + {root_p} ({}){swap_txt}",
                    sf.borrow()
                ));
                wl.set_text(&format!(
                    "Root partition {root_p} will be formatted as {}.",
                    sf.borrow()
                ));
            } else {
                let Some(disk) = sd.borrow().clone() else {
                    return;
                };
                let swap_mib: u64 = ssw.borrow().parse().unwrap_or(0);
                let swap_txt = if swap_mib > 0 {
                    format!(" + {}G Swap", swap_mib / 1024)
                } else {
                    String::new()
                };
                sp.set_text(&format!(
                    "Partitions: {} ({:.1} GiB) -> 512M EFI{swap_txt} + {} /",
                    disk.path,
                    disk.size_gib,
                    sf.borrow()
                ));
                wl.set_text(&format!(
                    "All existing partitions and data on {} will be permanently erased.",
                    disk.path
                ));
            }
            sbl.set_text(&format!("Bootloader: {}   Theme: {}", sb.borrow(), th.borrow()));
            su.set_text(&format!("Account: {u} ({pw_state})   Hostname: {host}"));
            sl.set_text(&format!("Location: {}", tz.borrow()));
            sk.set_text(&format!("Keyboard: {}", kb.borrow()));

            go(&st, &sr, 5, "summary");
        });
    }
    {
        let st = stack.clone();
        let sr = Rc::clone(&steps);
        ps_back.connect_clicked(move |_| go(&st, &sr, 4, "users"));
    }

    // Launch slick-install
    {
        let st = stack.clone();
        let steps_c = Rc::clone(&steps);
        let sd = Rc::clone(&selected_disk);
        let tz = Rc::clone(&sel_tz);
        let kb = Rc::clone(&sel_keymap);
        let th = Rc::clone(&sel_theme);
        let fs_r = Rc::clone(&sel_fs);
        let bl_r = Rc::clone(&sel_bl);
        let spm_r = Rc::clone(&sel_part_mode);
        let ssw_r = Rc::clone(&sel_swap_mib);
        let sfe_r = Rc::clone(&sel_format_efi);
        let mee_r = Rc::clone(&man_efi_path);
        let mre_r = Rc::clone(&man_root_path);
        let mse_r = Rc::clone(&man_swap_path);
        let sla_r = Rc::clone(&staged_layout_arg);
        let ue = user_entry.clone();
        let he = host_entry.clone();
        let pwe = pw_entry.clone();
        let ps = prog_status.clone();
        let pb = prog_bar.clone();
        let lv = log_view.clone();
        let db = done_badge.clone();
        let dt = done_title.clone();
        let ds = done_sub.clone();
        let rb = reboot_btn.clone();

        install_btn.connect_clicked(move |_| {
            let mode = spm_r.borrow().clone();
            let disk_path = sd.borrow().as_ref().map(|d| d.path.clone());
            if mode == "auto" && disk_path.is_none() {
                return;
            }
            let efi_p = mee_r.borrow().clone();
            let root_p = mre_r.borrow().clone();
            let swap_p = mse_r.borrow().clone();
            let layout_opt = sla_r.borrow().clone();
            let swap_mib = ssw_r.borrow().clone();
            let no_fmt_efi = *sfe_r.borrow() == "no";
            let host = {
                let h = he.text().trim().to_string();
                if h.is_empty() { "slickos".to_string() } else { h }
            };
            let user = ue.text().trim().to_string();
            let pass = pwe.text().to_string();
            let tz_v = tz.borrow().clone();
            let kb_v = kb.borrow().clone();
            let th_v = th.borrow().clone();
            let fs_v = fs_r.borrow().clone();
            let bl_v = bl_r.borrow().clone();

            set_step_state(&steps_c, 6, false);
            st.set_visible_child_name("install");
            ps.set_text("Starting installation...");
            pb.set_fraction(0.08);
            lv.buffer().set_text("");

            let (tx, rx) = mpsc::channel::<InstallMsg>();
            thread::spawn(move || {
                let installer = if PathBuf::from("/usr/bin/slick-install").exists() {
                    "/usr/bin/slick-install"
                } else {
                    "slick-install"
                };
                let dp = disk_path.unwrap_or_default();
                let part_args = if mode == "manual" {
                    let mut a = format!(
                        "--efi-part {} --root-part {}",
                        shell_quote(&efi_p),
                        shell_quote(&root_p)
                    );
                    if !swap_p.is_empty() {
                        a.push_str(&format!(" --swap-part {}", shell_quote(&swap_p)));
                    }
                    if no_fmt_efi {
                        a.push_str(" --no-format-efi");
                    }
                    a
                } else {
                    let mut a = format!("--disk {}", shell_quote(&dp));
                    if swap_mib != "0" {
                        a.push_str(&format!(" --swap-mib {}", shell_quote(&swap_mib)));
                    }
                    a
                };
                let cmd_str = if mode == "manual" {
                    let pre = if let Some(ref lay) = layout_opt {
                        format!(
                            "doas {} --disk {} --partition-only --layout {} 2>&1 && ",
                            installer,
                            shell_quote(&dp),
                            shell_quote(lay)
                        )
                    } else {
                        String::new()
                    };
                    format!(
                        "{}exec doas {} {} --hostname {} --username {} --password {} --timezone {} --keymap {} --filesystem {} --bootloader {} --theme {} --yes 2>&1",
                        pre,
                        installer,
                        part_args,
                        shell_quote(&host),
                        shell_quote(&user),
                        shell_quote(&pass),
                        shell_quote(&tz_v),
                        shell_quote(&kb_v),
                        shell_quote(&fs_v),
                        shell_quote(&bl_v),
                        shell_quote(&th_v)
                    )
                } else {
                    format!(
                        "exec doas {} {} --hostname {} --username {} --password {} --timezone {} --keymap {} --filesystem {} --bootloader {} --theme {} --yes 2>&1",
                        installer,
                        part_args,
                        shell_quote(&host),
                        shell_quote(&user),
                        shell_quote(&pass),
                        shell_quote(&tz_v),
                        shell_quote(&kb_v),
                        shell_quote(&fs_v),
                        shell_quote(&bl_v),
                        shell_quote(&th_v)
                    )
                };
                let mut child = match Command::new("sh")
                    .args(["-c", &cmd_str])
                    .stdout(Stdio::piped())
                    .spawn()
                {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(InstallMsg::Finished(Err(format!(
                            "Failed to launch slick-install: {e}"
                        ))));
                        return;
                    }
                };

                let mut last_err = String::new();
                if let Some(stdout) = child.stdout.take() {
                    let reader = BufReader::new(stdout);
                    for line in reader.lines().map_while(Result::ok) {
                        let clean = strip_ansi(&line);
                        if !clean.trim().is_empty() {
                            last_err = clean.clone();
                        }
                        if clean.contains("Partitioning") {
                            let _ = tx.send(InstallMsg::Progress(0.18, "Partitioning drive...".into()));
                        } else if clean.contains("Formatting") {
                            let _ = tx.send(InstallMsg::Progress(0.32, "Formatting partitions...".into()));
                        } else if clean.contains("Mounting") {
                            let _ = tx.send(InstallMsg::Progress(0.45, "Mounting target filesystems...".into()));
                        } else if clean.contains("Copying") {
                            let _ = tx.send(InstallMsg::Progress(0.62, "Copying SlickOS system files...".into()));
                        } else if clean.contains("Configuring") {
                            let _ = tx.send(InstallMsg::Progress(0.84, "Configuring user and bootloader...".into()));
                        } else if clean.contains("Syncing") {
                            let _ = tx.send(InstallMsg::Progress(0.95, "Syncing and unmounting...".into()));
                        }
                        let _ = tx.send(InstallMsg::Log(clean));
                    }
                }

                match child.wait() {
                    Ok(status) if status.success() => {
                        let _ = tx.send(InstallMsg::Progress(1.0, "Complete".into()));
                        let _ = tx.send(InstallMsg::Finished(Ok(())));
                    }
                    Ok(status) => {
                        let detail = if last_err.is_empty() {
                            format!("slick-install exited with status {status}")
                        } else {
                            last_err
                        };
                        let _ = tx.send(InstallMsg::Finished(Err(detail)));
                    }
                    Err(e) => {
                        let _ = tx.send(InstallMsg::Finished(Err(format!(
                            "Failed waiting on installer: {e}"
                        ))));
                    }
                }
            });

            let st_c = st.clone();
            let steps_done = Rc::clone(&steps_c);
            let ps_c = ps.clone();
            let pb_c = pb.clone();
            let lv_c = lv.clone();
            let db_c = db.clone();
            let dt_c = dt.clone();
            let ds_c = ds.clone();
            let rb_c = rb.clone();
            glib::timeout_add_local(Duration::from_millis(80), move || {
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        InstallMsg::Log(line) => {
                            let buf = lv_c.buffer();
                            let mut end = buf.end_iter();
                            buf.insert(&mut end, &format!("{line}\n"));
                            let end_mark = buf.create_mark(None, &buf.end_iter(), false);
                            lv_c.scroll_to_mark(&end_mark, 0.0, false, 0.0, 0.0);
                        }
                        InstallMsg::Progress(frac, text) => {
                            pb_c.set_fraction(frac);
                            ps_c.set_text(&text);
                        }
                        InstallMsg::Finished(Ok(())) => {
                            set_step_state(&steps_done, 6, true);
                            db_c.remove_css_class("err-badge");
                            db_c.add_css_class("done-badge");
                            db_c.set_text("✓");
                            dt_c.set_text("All Done");
                            ds_c.set_text("SlickOS has been installed. You can now restart your computer.");
                            rb_c.set_visible(true);
                            st_c.set_visible_child_name("done");
                            return glib::ControlFlow::Break;
                        }
                        InstallMsg::Finished(Err(err)) => {
                            db_c.remove_css_class("done-badge");
                            db_c.add_css_class("err-badge");
                            db_c.set_text("!");
                            dt_c.set_text("Installation Failed");
                            ds_c.set_text(&err);
                            rb_c.set_visible(false);
                            st_c.set_visible_child_name("done");
                            return glib::ControlFlow::Break;
                        }
                    }
                }
                glib::ControlFlow::Continue
            });
        });
    }

    win.present();
}

fn main() {
    let app = Application::builder()
        .application_id("org.slickos.installer")
        .build();
    app.connect_activate(build_ui);
    app.run();
}
