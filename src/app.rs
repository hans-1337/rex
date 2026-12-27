// SPDX-License-Identifier: GPL-3.0-only

//! The window: tabs, their parts, and everything that lies over them.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

use anyhow::Result;
use rusty_ui::{
    app_settings::{AppSettings, Values},
    canvas::Rect,
    files,
    lang::t,
    look::Look,
    menu::{self, Chosen, Item, Menu},
    settings::SettingsPage,
    terminal::{Cursor, Faces, Happened, Options, Palette, Style, Terminal},
    theme::with_opacity,
    ui::{Align, Button, Key, SMALL, TEXT, Ui},
    window::{CursorIcon, KeyPress, Pasted, Program, Win},
};

use crate::{
    Arguments,
    splits::{Tree, Way},
};

const BAR: f32 = 38.0;

struct Tab {
    tree: Tree,
    /// The part that gets the keys.
    part: usize,
    /// Only this part is shown.
    zoomed: bool,
    /// Given by the user. Otherwise, the program says what it is.
    name: Option<String>,
    /// It rang the bell while another tab was open.
    rang: bool,
}

/// What can be chosen in a menu.
#[derive(Clone)]
enum Action {
    /// The same as a shortcut.
    Do(&'static str),
    CloseTab(usize),
    CloseOthers(usize),
    Rename(usize),
}

enum Over {
    Menu(Menu<Action>),
    Rename(usize, String),
    /// Whether to close this tab, part or everything.
    Close(Close, String),
    /// Whether to paste this.
    Paste(String),
}

#[derive(Clone, Copy)]
enum Close {
    Part(usize),
    Tab(usize),
    Window,
}

pub struct Rex {
    description: AppSettings,
    values: Values,
    style: Style,
    parts: HashMap<usize, Terminal>,
    next_part: usize,
    tabs: Vec<Tab>,
    open: usize,
    settings: Option<SettingsPage>,
    over: Option<Over>,
    /// The search, and whether something was found.
    search: Option<(String, bool)>,
    /// How much larger the text is than in the settings.
    larger: f32,
    /// Where the parts were drawn.
    place: Rect,
    drawn: Instant,
    blinked: Instant,
    /// Something new waits to be drawn.
    late: bool,
}

impl Rex {
    pub fn new(description: AppSettings, arguments: Arguments, win: &mut Win) -> Result<Self> {
        let values = Values::read(&description);
        let style = style(&values, None, 0.0)?;
        let mut rex = Rex {
            settings: (arguments.settings).then(|| SettingsPage::new(description.clone())),
            description,
            values,
            style,
            parts: HashMap::new(),
            next_part: 0,
            tabs: Vec::new(),
            open: 0,
            over: None,
            search: None,
            larger: 0.0,
            place: Rect::default(),
            drawn: Instant::now(),
            blinked: Instant::now(),
            late: false,
        };
        let plain = arguments.folder.is_none() && arguments.command.is_none();
        if plain && rex.values.on("behavior.restore") {
            let saved = fs::read_to_string(session_file()).unwrap_or_default();
            for folder in saved.lines().take(20) {
                rex.add_tab(None, Some(folder.into()), win)?;
            }
        }
        if rex.tabs.is_empty() {
            let folder = arguments.folder.or_else(|| std::env::current_dir().ok());
            rex.add_tab(arguments.command, folder, win)?;
            rex.tabs[0].name = arguments.title;
        }
        rex.open = 0;
        Ok(rex)
    }

    // Tabs and their parts

    fn add_part(
        &mut self,
        command: Option<(String, Vec<String>)>,
        folder: Option<PathBuf>,
        win: &Win,
    ) -> Result<usize> {
        let shell = self.values.text("shell.command").trim();
        let mut shell = shell.split_whitespace().map(String::from);
        let command = command.or_else(|| Some((shell.next()?, shell.collect())));
        let options = Options {
            command,
            folder,
            env: HashMap::from([
                ("TERM_PROGRAM".into(), "rex".into()),
                (
                    "TERM_PROGRAM_VERSION".into(),
                    env!("CARGO_PKG_VERSION").into(),
                ),
            ]),
            history: self.values.number("performance.history") as usize,
        };
        let part = self.next_part;
        let terminal = Terminal::new(options, self.style.clone(), win.waker())?;
        self.parts.insert(part, terminal);
        self.next_part += 1;
        Ok(part)
    }

    fn add_tab(
        &mut self,
        command: Option<(String, Vec<String>)>,
        folder: Option<PathBuf>,
        win: &Win,
    ) -> Result<()> {
        let part = self.add_part(command, folder, win)?;
        let tab = Tab {
            tree: Tree::Part(part),
            part,
            zoomed: false,
            name: None,
            rang: false,
        };
        let at = (self.open + 1).min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.show_tab(at);
        Ok(())
    }

    fn show_tab(&mut self, index: usize) {
        self.open = index.min(self.tabs.len().saturating_sub(1));
        self.search = None;
        if let Some(tab) = self.tabs.get_mut(self.open) {
            tab.rang = false;
        }
    }

    fn terminal(&mut self) -> Option<&mut Terminal> {
        let part = self.tabs.get(self.open)?.part;
        self.parts.get_mut(&part)
    }

    /// The folder for something new.
    fn folder(&mut self) -> Option<PathBuf> {
        let same = self.values.on("shell.same_folder");
        let folder = same.then(|| self.terminal()?.folder()).flatten();
        folder.or_else(std::env::home_dir)
    }

    fn split(&mut self, side_by_side: bool, win: &Win) {
        let folder = self.folder();
        match self.add_part(None, folder, win) {
            Ok(new) => {
                if let Some(tab) = self.tabs.get_mut(self.open) {
                    tab.tree.split(tab.part, new, side_by_side);
                    tab.part = new;
                    tab.zoomed = false;
                }
            }
            Err(err) => eprintln!("Couldn't start another shell: {err}"),
        }
    }

    fn close_part(&mut self, part: usize, win: &mut Win) {
        self.parts.remove(&part);
        let Some(index) = (self.tabs.iter()).position(|tab| tab.tree.parts().contains(&part))
        else {
            return;
        };
        let tab = &mut self.tabs[index];
        if tab.tree.remove(part) {
            tab.zoomed = false;
            if tab.part == part {
                tab.part = tab.tree.parts()[0];
            }
        } else {
            self.close_tab(index, win);
        }
    }

    fn close_tab(&mut self, index: usize, win: &mut Win) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            self.save_session();
            return win.close();
        }
        for part in self.tabs.remove(index).tree.parts() {
            self.parts.remove(&part);
        }
        let open = match self.open > index {
            true => self.open - 1,
            false => self.open,
        };
        self.show_tab(open);
    }

    /// The names of programs that would be ended.
    fn running(&self, close: Close) -> Vec<String> {
        let parts = match close {
            Close::Part(part) => vec![part],
            Close::Tab(index) => (self.tabs.get(index)).map_or(Vec::new(), |tab| tab.tree.parts()),
            Close::Window => self.parts.keys().copied().collect(),
        };
        let terminals = parts.iter().filter_map(|part| self.parts.get(part));
        let mut names: Vec<_> = terminals.filter_map(Terminal::running).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Asks first if something still runs. Returns whether it is closed.
    fn close(&mut self, close: Close, win: &mut Win) -> bool {
        let running = self.running(close);
        if !running.is_empty() && self.values.on("behavior.confirm_close") {
            self.over = Some(Over::Close(close, running.join(", ")));
            return false;
        }
        self.close_now(close, win);
        true
    }

    fn close_now(&mut self, close: Close, win: &mut Win) {
        match close {
            Close::Part(part) => self.close_part(part, win),
            Close::Tab(index) => self.close_tab(index, win),
            Close::Window => {
                self.save_session();
                win.close();
            }
        }
    }

    fn save_session(&self) {
        if !self.values.on("behavior.restore") {
            return;
        }
        let folders = self.tabs.iter().filter_map(|tab| {
            let folder = self.parts.get(&tab.part)?.folder()?;
            Some(format!("{}\n", folder.display()))
        });
        if let Err(err) = files::write(&session_file(), &folders.collect::<String>()) {
            eprintln!("Couldn't save the tabs: {err}");
        }
    }

    fn label(&self, tab: &Tab) -> String {
        if let Some(name) = &tab.name {
            return name.clone();
        }
        let Some(terminal) = self.parts.get(&tab.part) else {
            return String::new();
        };
        if !terminal.title().is_empty() {
            return terminal.title().into();
        }
        let folder = terminal.folder().unwrap_or_default();
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        terminal.running().or(name).unwrap_or_else(|| "/".into())
    }

    // What shortcuts and menus do

    fn act(&mut self, action: &str, win: &mut Win) {
        let part = self.tabs.get(self.open).map(|tab| tab.part);
        let count = self.tabs.len();
        match action {
            "new_tab" => {
                let folder = self.folder();
                if let Err(err) = self.add_tab(None, folder, win) {
                    eprintln!("Couldn't start another shell: {err}");
                }
            }
            "close" => {
                if let Some(part) = part {
                    self.close(Close::Part(part), win);
                }
            }
            "next_tab" => self.show_tab((self.open + 1) % count),
            "previous_tab" => self.show_tab((self.open + count - 1) % count),
            "rename" => self.over = Some(self.rename(self.open)),
            "new_window" => {
                let folder = self.folder().unwrap_or_default();
                let program = std::env::current_exe().unwrap_or_else(|_| "rex".into());
                let started = Command::new(program).arg("-d").arg(folder).spawn();
                match started {
                    Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
                    Err(err) => eprintln!("Couldn't open a window: {err}"),
                }
            }
            "split_right" => self.split(true, win),
            "split_down" => self.split(false, win),
            "focus_left" => self.go(Way::Left),
            "focus_right" => self.go(Way::Right),
            "focus_up" => self.go(Way::Up),
            "focus_down" => self.go(Way::Down),
            "zoom" => {
                if let Some(tab) = self.tabs.get_mut(self.open) {
                    tab.zoomed = !tab.zoomed && tab.tree.parts().len() > 1;
                }
            }
            "larger" => self.resize_text(1.0),
            "smaller" => self.resize_text(-1.0),
            "normal_size" => self.resize_text(-self.larger),
            "fullscreen" => win.set_fullscreen(!win.fullscreen),
            "settings" => {
                self.settings = match self.settings {
                    Some(_) => None,
                    None => Some(SettingsPage::new(self.description.clone())),
                };
            }
            "search" => {
                self.search = match self.search {
                    Some(_) => None,
                    None => Some((String::new(), true)),
                };
            }
            "paste" => win.paste(),
            _ => {
                if let Some(terminal) = self.terminal() {
                    act_in_terminal(terminal, action, win);
                }
            }
        }
        win.redraw();
    }

    fn rename(&self, index: usize) -> Over {
        let name = self.tabs.get(index).map(|tab| self.label(tab));
        Over::Rename(index, name.unwrap_or_default())
    }

    fn go(&mut self, way: Way) {
        let place = self.place;
        if let Some(tab) = self.tabs.get_mut(self.open)
            && let Some(next) = tab.tree.next(place, tab.part, way)
        {
            tab.part = next;
            tab.zoomed = false;
        }
    }

    fn resize_text(&mut self, by: f32) {
        self.larger += by;
        self.use_style();
    }

    fn use_style(&mut self) {
        match style(&self.values, Some(&self.style), self.larger) {
            Ok(style) => self.style = style,
            Err(err) => return eprintln!("Couldn't use these settings: {err}"),
        }
        let history = self.values.number("performance.history") as usize;
        for terminal in self.parts.values_mut() {
            terminal.set_style(self.style.clone(), history);
        }
    }

    /// The time between two pictures, if the settings limit that.
    fn pause(&self, focused: bool) -> Duration {
        let limit = match self.values.text("performance.fps").parse::<f32>() {
            Ok(limit) if limit > 0.0 => limit,
            _ => 1000.0,
        };
        let limit = match !focused && self.values.on("performance.slow_unfocused") {
            true => limit.min(10.0),
            false => limit,
        };
        Duration::from_secs_f32(1.0 / limit)
    }

    // Drawing

    fn draw_bar(&mut self, ui: &mut Ui, win: &mut Win, bar: Rect) {
        ui.fill(bar, 0.0, ui.theme.frame);
        let count = self.tabs.len();
        let buttons = 84.0;
        let width = ((bar.w - buttons - 8.0) / count as f32).clamp(40.0, 220.0);
        let labels: Vec<String> = self.tabs.iter().map(|tab| self.label(tab)).collect();
        let mut action = None;
        let mut moved = None;
        // The one that is carried is drawn over the others.
        let mut order: Vec<usize> = (0..count).filter(|index| *index != self.open).collect();
        order.push(self.open);
        for index in order {
            let place = Rect::new(
                bar.x + 6.0 + index as f32 * width,
                bar.y + 5.0,
                width - 4.0,
                bar.h - 9.0,
            );
            let drag = ui.drag(("tab", index), place);
            let mut shown = place;
            if let Some((x, _)) = drag.moved {
                shown.x = (place.x + x).clamp(bar.x, bar.right() - buttons - width);
                let target = ((shown.x - bar.x + width / 2.0) / width) as usize;
                let target = target.min(count - 1);
                if target != index {
                    moved = Some((index, target));
                }
                ui.memory.moving = true;
            }
            let selected = index == self.open;
            let radius = ui.radius();
            if selected {
                ui.fill(shown, radius, self.style.palette.background);
                ui.outline(shown, radius, ui.theme.border);
            } else {
                ui.highlight(shown, radius, drag.response);
            }
            if drag.response.hovered && ui.input.press == Some(Button::Left) {
                action = Some(Action::Do("show"));
                self.show_tab(index);
            }
            if ui.input.clicks == 2 && drag.response.hovered && ui.input.press.is_some() {
                action = Some(Action::Rename(index));
            }
            if drag.response.middle() {
                action = Some(Action::CloseTab(index));
            }
            if drag.response.right() {
                let at = ui.memory.mouse.unwrap_or_default();
                self.over = Some(Over::Menu(self.tab_menu(index, at)));
            }
            let mut style = match selected {
                true => ui.style(TEXT),
                false => ui.dim(TEXT),
            };
            if selected {
                style.color = self.style.palette.text;
            }
            let mut x = shown.x + 12.0;
            if self.tabs[index].rang {
                let dot = Rect::new(x, shown.middle().1 - 3.0, 6.0, 6.0);
                ui.fill(dot, 3.0, ui.theme.accent);
                x += 12.0;
            }
            let close = Rect::new(shown.right() - 26.0, shown.y + 4.0, 22.0, shown.h - 8.0);
            let room = Rect::new(x, shown.y, close.x - x - 2.0, shown.h);
            ui.text(room, Align::Left, style, &labels[index]);
            if (selected || drag.response.hovered) && width > 70.0 {
                let color = with_opacity(style.color, 0.6);
                let response = ui.touch(("close tab", index), close);
                ui.highlight(close, 4.0, response);
                ui.icon("close", close.middle(), 10.0, color);
                if response.left() {
                    action = Some(Action::CloseTab(index));
                }
            }
        }
        let after = (bar.x + 8.0 + count as f32 * width).min(bar.right() - buttons);
        let button = |x: f32| Rect::new(x, bar.y + 5.0, 32.0, bar.h - 10.0);
        if ui.icon_button("new tab", button(after), "plus") {
            action = Some(Action::Do("new_tab"));
        }
        if ui.icon_button("menu", button(bar.right() - 38.0), "bars") {
            let at = (bar.right() - 6.0, bar.bottom());
            self.over = Some(Over::Menu(self.main_menu(at)));
        }
        if let Some((from, to)) = moved {
            // Dropping isn't needed: it takes its place while it moves.
            if ui.input.release == Some(Button::Left) {
                let tab = self.tabs.remove(from);
                self.tabs.insert(to, tab);
                self.open = to;
            }
        }
        if let Some(action) = action {
            self.choose(action, win);
            ui.memory.again = true;
        }
    }

    fn keys(&self, action: &str) -> String {
        self.values.text(&format!("keys.{action}")).to_string()
    }

    fn item(&self, icon: &'static str, label: &str, action: &'static str) -> Item<Action> {
        Item::new(icon, label, Action::Do(action)).keys(&self.keys(action))
    }

    fn main_menu(&self, at: (f32, f32)) -> Menu<Action> {
        Menu::new(
            at,
            vec![
                self.item("plus", t("New tab", "Nový panel"), "new_tab"),
                self.item("window", t("New window", "Nové okno"), "new_window"),
                Item::line(),
                self.item(
                    "split-right",
                    t("Split to the right", "Rozdělit doprava"),
                    "split_right",
                ),
                self.item(
                    "split-down",
                    t("Split downwards", "Rozdělit dolů"),
                    "split_down",
                ),
                Item::line(),
                self.item("search", t("Search", "Hledat"), "search"),
                self.item("display", t("Full screen", "Celá obrazovka"), "fullscreen"),
                self.item("settings", t("Settings", "Nastavení"), "settings"),
            ],
        )
    }

    fn tab_menu(&self, index: usize, at: (f32, f32)) -> Menu<Action> {
        let mut items = vec![
            Item::new("edit", t("Rename…", "Přejmenovat…"), Action::Rename(index)),
            self.item("plus", t("New tab", "Nový panel"), "new_tab"),
            Item::line(),
            Item::new("close", t("Close", "Zavřít"), Action::CloseTab(index)),
        ];
        if self.tabs.len() > 1 {
            let others = t("Close the others", "Zavřít ostatní");
            items.push(Item::new("", others, Action::CloseOthers(index)));
        }
        Menu::new(at, items)
    }

    fn text_menu(&mut self, at: (f32, f32)) -> Menu<Action> {
        let selected = self
            .terminal()
            .is_some_and(|terminal| terminal.has_selection());
        let mut items = vec![];
        if selected {
            items.push(self.item("copy", t("Copy", "Kopírovat"), "copy"));
        }
        items.extend([
            self.item("paste", t("Paste", "Vložit"), "paste"),
            self.item("", t("Select everything", "Vybrat vše"), "select_all"),
            self.item("search", t("Search", "Hledat"), "search"),
            Item::line(),
            self.item(
                "split-right",
                t("Split to the right", "Rozdělit doprava"),
                "split_right",
            ),
            self.item(
                "split-down",
                t("Split downwards", "Rozdělit dolů"),
                "split_down",
            ),
            self.item("close", t("Close this part", "Zavřít tuto část"), "close"),
            Item::line(),
            self.item("settings", t("Settings", "Nastavení"), "settings"),
        ]);
        Menu::new(at, items)
    }

    fn choose(&mut self, action: Action, win: &mut Win) {
        match action {
            Action::Do(action) => self.act(action, win),
            Action::CloseTab(index) => drop(self.close(Close::Tab(index), win)),
            Action::Rename(index) => self.over = Some(self.rename(index)),
            Action::CloseOthers(index) => {
                for other in (0..self.tabs.len()).rev().filter(|other| *other != index) {
                    if !self.close(Close::Tab(other), win) {
                        break;
                    }
                }
            }
        }
    }

    fn draw_parts(&mut self, ui: &mut Ui, win: &mut Win, area: Rect) {
        self.place = area;
        let quiet = self.over.is_none() && self.settings.is_none();
        let Some(tab) = self.tabs.get_mut(self.open) else {
            return;
        };
        let places = match tab.zoomed {
            true => vec![(tab.part, area)],
            false => tab.tree.places(area),
        };
        let several = places.len() > 1;
        if several {
            ui.fill(area, 0.0, ui.theme.frame);
        }
        let mut clicked = None;
        let mut menu = None;
        for (part, place) in &places {
            let focused = *part == tab.part && win.focused && quiet && self.search.is_none();
            if let Some(terminal) = self.parts.get_mut(part) {
                terminal.draw(ui, win, *part, *place, focused);
            }
            if let Some(at) = menu::wants_menu(ui, *place) {
                clicked = Some(*part);
                menu = Some(at);
            } else if ui.input.press.is_some()
                && ui.memory.mouse.is_some_and(|mouse| place.contains(mouse))
            {
                clicked = Some(*part);
            }
            if several && *part == tab.part {
                ui.outline(*place, 0.0, with_opacity(ui.theme.accent, 0.8));
            }
        }
        if !tab.zoomed {
            // The gaps between the parts can be moved.
            let mut index = 0;
            let accent = ui.theme.accent;
            tab.tree.gaps(area, &mut |gap, whole, side_by_side, share| {
                let grip = match side_by_side {
                    true => Rect::new(gap.x - 2.0, gap.y, gap.w + 4.0, gap.h),
                    false => Rect::new(gap.x, gap.y - 2.0, gap.w, gap.h + 4.0),
                };
                let response = ui.touch(("gap", index), grip);
                index += 1;
                if response.hovered || response.held {
                    win.set_cursor(match side_by_side {
                        true => CursorIcon::ColResize,
                        false => CursorIcon::RowResize,
                    });
                    ui.fill(gap, 0.0, accent);
                }
                if let (true, Some((x, y))) = (response.held, ui.memory.mouse) {
                    *share = match side_by_side {
                        true => (x - whole.x) / whole.w,
                        false => (y - whole.y) / whole.h,
                    }
                    .clamp(0.1, 0.9);
                }
            });
        }
        if let Some(part) = clicked
            && tab.part != part
        {
            tab.part = part;
            ui.memory.again = true;
        }
        if let Some(at) = menu.filter(|_| quiet) {
            self.over = Some(Over::Menu(self.text_menu(at)));
        }
    }

    fn draw_search(&mut self, ui: &mut Ui, area: Rect) {
        let Some((mut text, mut found)) = self.search.take() else {
            return;
        };
        let width = 340.0_f32.min(area.w - 20.0);
        let frame = Rect::new(area.right() - width - 14.0, area.y + 10.0, width, 46.0);
        menu::shadow(ui, frame);
        ui.touch("search box", frame);
        let key = ui.input.key;
        let up = !ui.input.shift;
        if matches!(key, Some(Key::Enter | Key::Escape | Key::Up | Key::Down)) {
            ui.input.key = None;
        }
        let field = Rect::new(frame.x + 8.0, frame.y + 7.0, width - 112.0, 32.0);
        let hint = t("Search", "Hledat");
        let changed = ui.field("search", field, &mut text, hint, false, true);
        let button = |index: f32| {
            Rect::new(
                frame.right() - 100.0 + index * 31.0,
                frame.y + 8.0,
                30.0,
                30.0,
            )
        };
        let mut way = None;
        if ui.icon_button("search up", button(0.0), "up") || key == Some(Key::Up) {
            way = Some(true);
        }
        if ui.icon_button("search down", button(1.0), "down") || key == Some(Key::Down) {
            way = Some(false);
        }
        if key == Some(Key::Enter) {
            way = Some(up);
        }
        let close = ui.icon_button("search close", button(2.0), "close");
        if let Some(terminal) = self.terminal() {
            if changed {
                terminal.unselect();
                way = Some(true);
            }
            if let Some(up) = way {
                found = text.is_empty() || terminal.search(&text, up);
                ui.memory.again = true;
            }
        }
        // Only if it doesn't cover the text.
        let written = ui.text_width(&text, ui.style(TEXT));
        if !found && written < field.w - 100.0 {
            let place = Rect::new(field.x, field.y, field.w - 10.0, field.h);
            let text = t("not found", "nenalezeno");
            ui.text(place, Align::Right, ui.dim(SMALL), text);
        }
        if close || key == Some(Key::Escape) {
            ui.memory.focus = None;
            ui.memory.again = true;
        } else {
            self.search = Some((text, found));
        }
    }

    fn draw_over(&mut self, ui: &mut Ui, win: &mut Win) {
        let area = win.area;
        match self.over.take() {
            None => {}
            Some(Over::Menu(mut menu)) => match menu.draw(ui, area) {
                Chosen::Open => self.over = Some(Over::Menu(menu)),
                Chosen::Closed => ui.memory.again = true,
                Chosen::Action(action) => {
                    self.choose(action, win);
                    ui.memory.again = true;
                }
            },
            Some(Over::Rename(index, mut name)) => {
                let title = t("Name of the tab", "Název panelu");
                let (save, cancel) = (t("Rename", "Přejmenovat"), t("Cancel", "Zrušit"));
                match menu::ask_text(ui, area, title, &mut name, save, cancel) {
                    None => self.over = Some(Over::Rename(index, name)),
                    Some(None) => {}
                    Some(Some(name)) => {
                        if let Some(tab) = self.tabs.get_mut(index) {
                            // Without a name, the program decides again.
                            tab.name = Some(name).filter(|name| !name.trim().is_empty());
                        }
                    }
                }
            }
            Some(Over::Close(close, names)) => {
                let title = t("Something is still running", "Něco ještě běží");
                let text = t("Closing this ends:", "Zavřením se ukončí:");
                let text = format!("{text} {names}");
                let buttons = [t("Close", "Zavřít"), t("Cancel", "Zrušit")];
                match menu::question(ui, area, title, &text, &buttons, true) {
                    None => self.over = Some(Over::Close(close, names)),
                    Some(0) => self.close_now(close, win),
                    Some(_) => {}
                }
            }
            Some(Over::Paste(text)) => {
                let title = t("Paste several lines?", "Vložit více řádků?");
                let buttons = [t("Paste", "Vložit"), t("Cancel", "Zrušit")];
                match menu::question(ui, area, title, &text, &buttons, false) {
                    None => self.over = Some(Over::Paste(text)),
                    Some(0) => {
                        if let Some(terminal) = self.terminal() {
                            terminal.paste(&text);
                        }
                    }
                    Some(_) => {}
                }
            }
        }
    }
}

fn act_in_terminal(terminal: &mut Terminal, action: &str, win: &mut Win) {
    match action {
        "copy" => {
            if let Some(text) = terminal.selected_text() {
                win.copy_text(text);
            }
        }
        "select_all" => terminal.select_all(),
        "page_up" => terminal.scroll_page(true),
        "page_down" => terminal.scroll_page(false),
        "to_top" => terminal.scroll_to_end(true),
        "to_end" => terminal.scroll_to_end(false),
        "clear" => terminal.clear_history(),
        _ => {}
    }
}

fn session_file() -> PathBuf {
    files::state_home().join("rex/tabs")
}

/// The fonts of the old style are used again if they are the same.
fn style(values: &Values, old: Option<&Style>, larger: f32) -> Result<Style> {
    let family = match values.text("look.mono_font").trim() {
        "" => "monospace",
        family => family,
    };
    let faces = old.map(|old| old.faces.clone());
    let faces = match faces.filter(|faces| faces.borrow().family() == family) {
        Some(faces) => faces,
        None => Faces::new(family)?,
    };
    Ok(Style {
        faces,
        size: (values.number("look.font_size") + larger).clamp(5.0, 80.0),
        line_height: values.number("look.line_height").clamp(0.5, 3.0),
        palette: Palette::new(values.text("look.palette"), values.look().dark),
        opacity: values.number("look.opacity").clamp(0.0, 1.0),
        padding: values.number("look.padding").clamp(0.0, 100.0),
        cursor: match values.text("cursor.shape") {
            "line" => Cursor::Line,
            "underline" => Cursor::Underline,
            _ => Cursor::Block,
        },
        blink: values.on("cursor.blink"),
        bold_is_bright: values.on("look.bold_bright"),
        copy_selected: values.on("behavior.copy_selected"),
        wheel_lines: values.number("performance.wheel_lines").max(1.0),
    })
}

impl Program for Rex {
    fn draw(&mut self, ui: &mut Ui, win: &mut Win) {
        self.drawn = Instant::now();
        self.late = false;
        let mut area = win.area;
        let bar = self.tabs.len() > 1 || self.values.on("tabs.always") || self.settings.is_some();
        if bar && !win.fullscreen {
            let top = self.values.text("tabs.position") != "bottom";
            let y = if top { area.y } else { area.bottom() - BAR };
            self.draw_bar(ui, win, Rect::new(area.x, y, area.w, BAR));
            area.h -= BAR;
            if top {
                area.y += BAR;
            }
        }
        if let Some(mut settings) = self.settings.take() {
            let closes = self.over.is_none() && ui.input.key == Some(Key::Escape);
            settings.draw(ui, area);
            let close = Rect::new(area.right() - 46.0, area.y + 14.0, 32.0, 32.0);
            // Escape leaves a text field first.
            let used = ui.memory.focus.is_some() || ui.memory.again;
            if ui.icon_button("close settings", close, "close") || (closes && !used) {
                ui.memory.again = true;
            } else {
                self.settings = Some(settings);
            }
        } else {
            self.draw_parts(ui, win, area);
            self.draw_search(ui, area);
        }
        self.draw_over(ui, win);

        let title = self.tabs.get(self.open).map(|tab| self.label(tab));
        win.set_title(title.unwrap_or_else(|| "rex".into()));
    }

    fn look(&self) -> Look {
        self.values.look()
    }

    fn key(&mut self, key: &KeyPress, win: &mut Win) -> bool {
        if self.over.is_some() {
            return false;
        }
        let shortcut = match key.shortcut.as_str() {
            // The same keys on other layouts.
            "Ctrl+equal" | "Ctrl+Shift+plus" => "Ctrl+plus",
            _ if key.ctrl && !key.shift && !key.alt && key.code == 11 => "Ctrl+0",
            shortcut => shortcut,
        };
        if let Some(action) = self.values.action(shortcut).map(String::from) {
            // Going to another part is only a shortcut if there is one.
            let parts = self
                .tabs
                .get(self.open)
                .map_or(0, |tab| tab.tree.parts().len());
            let useless = action.starts_with("focus_") && parts < 2;
            let in_settings = self.settings.is_some() && action != "settings";
            if !useless && !in_settings {
                self.act(&action, win);
                return true;
            }
        }
        if key.alt && !key.ctrl && !key.shift && (2..=10).contains(&key.code) {
            let index = key.code as usize - 2;
            if index < self.tabs.len() {
                self.show_tab(index);
                win.redraw();
                return true;
            }
        }
        if self.settings.is_some() || self.search.is_some() {
            return false;
        }
        let keep = self.values.on("shell.keep_open");
        let part = self.tabs.get(self.open).map(|tab| tab.part);
        let Some(terminal) = self.terminal() else {
            return false;
        };
        if terminal.ended().is_some() {
            // It only stayed open to show what went wrong.
            if let (true, Some(part), Some(Key::Enter)) = (keep, part, key.key) {
                self.close_part(part, win);
                win.redraw();
            }
            return true;
        }
        terminal.key(key)
    }

    fn pasted(&mut self, what: Pasted, win: &mut Win) {
        let warn = self.values.on("behavior.warn_paste");
        let Some(terminal) = self.terminal() else {
            return;
        };
        let text = match what {
            Pasted::Text(text) => text,
            Pasted::Files(files, _) => {
                // In a way that the shell understands.
                let quoted = |file: &PathBuf| {
                    format!("'{}'", file.display().to_string().replace('\'', "'\\''"))
                };
                files.iter().map(quoted).collect::<Vec<_>>().join(" ")
            }
        };
        if warn && text.trim_end().contains('\n') && !terminal.takes_pastes() {
            self.over = Some(Over::Paste(text));
        } else {
            terminal.paste(&text);
        }
        win.redraw();
    }

    fn woken(&mut self, win: &mut Win) {
        let mut ended = Vec::new();
        let shown = (self.tabs.get(self.open)).map_or(Vec::new(), |tab| tab.tree.parts());
        let mut fresh = false;
        for (part, terminal) in &mut self.parts {
            let (is_fresh, happened) = terminal.update(win);
            fresh |= !happened.is_empty() || (is_fresh && shown.contains(part));
            for happened in happened {
                match happened {
                    Happened::Ended => ended.push(*part),
                    Happened::Bell if self.values.on("behavior.bell") && !shown.contains(part) => {
                        let mut tabs = self.tabs.iter_mut();
                        if let Some(tab) = tabs.find(|tab| tab.tree.parts().contains(part)) {
                            tab.rang = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        for part in ended {
            let failed = (self.parts.get(&part))
                .and_then(|terminal| terminal.ended().flatten())
                .is_some_and(|status| !status.success() && status.code() != Some(130));
            if !failed || !self.values.on("shell.keep_open") {
                self.close_part(part, win);
                fresh = true;
            }
        }
        // Not more often than the settings allow.
        let since = self.drawn.elapsed();
        let pause = self.pause(win.focused);
        self.late |= fresh;
        if self.late {
            match since >= pause {
                true => win.redraw(),
                false => win.wake_in(pause - since),
            }
        }
        if self.blinked.elapsed() >= Duration::from_millis(520) {
            self.blinked = Instant::now();
            let part = self.tabs.get(self.open).map(|tab| tab.part);
            if win.focused
                && let Some(terminal) = part.and_then(|part| self.parts.get_mut(&part))
            {
                terminal.blink(win);
            }
        }
    }

    fn settings_changed(&mut self, win: &mut Win) {
        self.values = Values::read(&self.description);
        self.use_style();
        win.redraw();
    }

    fn focused(&mut self, focused: bool, _: &mut Win) {
        if let Some(terminal) = self.terminal() {
            terminal.focus(focused);
        }
    }

    fn may_close(&mut self, win: &mut Win) -> bool {
        self.close(Close::Window, win)
    }

    fn see_through(&self) -> bool {
        self.style.opacity < 1.0
    }
}
