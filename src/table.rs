//! The table of the apps.

use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, SelectionKey, Sizable as _, h_flex,
        table::{Column, TableDelegate, TableState},
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use rust_i18n::t;

use crate::{
    describe::{describe, matches, plain},
    engine::{App, Row},
    format,
    style::{self, split_bar, spoken},
};

type TableContext<'a> = Context<'a, TableState<Apps>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    App,
    Now,
    Energy,
    Charge,
    SinceOpen,
    Cpu,
    Gpu,
    Wakeups,
    Disk,
    Memory,
}

/// The columns and their widths. The apps column takes the space that is left.
const COLUMNS: [(Col, f32); 10] = [
    (Col::App, 280.),
    (Col::Now, 108.),
    (Col::Energy, 176.),
    (Col::Charge, 92.),
    (Col::SinceOpen, 142.),
    (Col::Cpu, 78.),
    (Col::Gpu, 78.),
    (Col::Wakeups, 92.),
    (Col::Disk, 76.),
    (Col::Memory, 82.),
];

impl Col {
    fn title(self) -> Cow<'static, str> {
        match self {
            Self::App => t!("App"),
            Self::Now => t!("Now (mW)"),
            Self::Energy => t!("Energy (mWh)"),
            Self::Charge => t!("Charge (%)"),
            Self::SinceOpen => t!("Since launch (mWh)"),
            Self::Cpu => t!("CPU (%)"),
            Self::Gpu => t!("GPU (%)"),
            Self::Wakeups => t!("Wakeups/s"),
            Self::Disk => t!("Disk/s"),
            Self::Memory => t!("Memory"),
        }
    }

    fn help(self) -> Cow<'static, str> {
        match self {
            Self::App => t!("Each app includes all its processes"),
            Self::Now => t!("Power used right now by the CPU, GPU and Neural Engine"),
            Self::Energy => {
                t!("Energy used in the selected period, split into CPU, GPU and Neural Engine")
            }
            Self::Charge => t!("Energy used in the period, as a share of a full battery"),
            Self::SinceOpen => t!("Energy used since the app was launched"),
            Self::Cpu => t!("CPU time: 100% is one core that is always busy"),
            Self::Gpu => t!("GPU time: 100% is the GPU always busy"),
            Self::Wakeups => t!(
                "How many times a second the app wakes the CPU: many wakeups use energy even when \
                 the app looks idle"
            ),
            Self::Disk => t!("Data read and written every second"),
            Self::Memory => t!("Memory in use"),
        }
    }
}

pub struct Apps {
    all: Vec<Row>,
    /// The rows of `all` that match the search, in order.
    rows: Vec<usize>,
    search: String,
    sort: Col,
    descending: bool,
    /// Joules of the app that used the most in the period.
    most: f64,
    /// Joules of a full battery.
    full: Option<f64>,
    /// The space for all the columns.
    pub width: f32,
    icons: HashMap<u32, Option<Arc<Image>>>,
}

impl Default for Apps {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            rows: Vec::new(),
            search: String::new(),
            sort: Col::Energy,
            descending: true,
            most: 0.,
            full: None,
            width: 0.,
            icons: HashMap::new(),
        }
    }
}

impl Apps {
    pub fn show(&mut self, rows: Vec<Row>, full: Option<f64>) {
        let joules = rows.iter().map(|row| row.energy.total());
        self.most = joules.fold(0., f64::max);
        (self.all, self.full) = (rows, full);
        self.arrange();
    }

    pub fn search(&mut self, text: &str) {
        self.search = plain(text.trim());
        self.arrange();
    }

    fn row(&self, row: usize) -> Option<&Row> {
        self.rows.get(row).map(|ix| &self.all[*ix])
    }

    pub fn app(&self, row: usize) -> Option<u32> {
        self.row(row).map(|row| row.app.id)
    }

    pub fn row_of(&self, app: u32) -> Option<usize> {
        self.rows.iter().position(|ix| self.all[*ix].app.id == app)
    }

    fn sort_by(&mut self, col: Col) {
        // Numbers start from the largest, names from A.
        self.descending = if self.sort == col {
            !self.descending
        } else {
            col != Col::App
        };
        self.sort = col;
        self.arrange();
    }

    fn arrange(&mut self) {
        // Every reading takes thousands of comparisons: the value of a row is worked out only once.
        let mut rows: Vec<_> = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, row)| matches(&row.app, &self.search))
            .map(|(ix, row)| (self.value(row, self.sort), ix))
            .collect();
        rows.sort_by(|(a, a_ix), (b, b_ix)| {
            let by_name = || by_name(&self.all[*a_ix].app, &self.all[*b_ix].app);
            if self.sort == Col::App && self.descending {
                return by_name().reverse();
            }
            // What has no value, like a closed app, stays at the bottom.
            let order = match (a, b) {
                (Some(a), Some(b)) if self.descending => b.total_cmp(a),
                (Some(a), Some(b)) => a.total_cmp(b),
                (a, b) => b.is_some().cmp(&a.is_some()),
            };
            order.then_with(by_name)
        });
        self.rows = rows.into_iter().map(|(_, ix)| ix).collect();
    }

    fn value(&self, row: &Row, col: Col) -> Option<f64> {
        let live = row.live.as_ref();
        let value = match col {
            Col::App => None,
            Col::Now => live.map(|live| live.rate.energy.total() * 1e3),
            Col::Energy => Some(row.energy.total() / 3.6),
            Col::Charge => self.full.map(|full| row.energy.total() / full * 100.),
            Col::SinceOpen => live.map(|live| live.since_open.energy.total() / 3.6),
            Col::Cpu => live.map(|live| live.rate.cpu_secs * 100.),
            Col::Gpu => live.map(|live| live.rate.gpu_secs * 100.),
            Col::Wakeups => live.map(|live| live.rate.wakeups),
            Col::Disk => live.map(|live| live.rate.disk_bytes),
            Col::Memory => live.map(|live| live.rate.memory),
        };
        // macOS charges an app late for the work others did for it:
        // for a moment a value can be negative.
        value.map(|value| value.max(0.))
    }

    /// The text of a cell; empty if the value is too small to be seen.
    fn text(&self, row: &Row, col: Col) -> String {
        let decimals = match col {
            Col::App => return row.app.name.clone(),
            Col::Charge => 2,
            Col::Wakeups => 0,
            _ => 1,
        };
        match self.value(row, col) {
            Some(value) if col == Col::Disk && value < 50. => String::new(),
            Some(value) if matches!(col, Col::Disk | Col::Memory) => format::bytes(value),
            Some(value) if value >= 0.5 * 0.1f64.powi(decimals) => {
                format::number(value, decimals as usize)
            }
            _ => String::new(),
        }
    }

    /// The Finder icon for apps; a symbol for the rest.
    pub fn icon(&mut self, app: &Arc<App>, size: f32, cx: &mut TableContext) -> AnyElement {
        if !app.is_bundle() {
            let name = if app.is_service() {
                IconName::Settings
            } else {
                IconName::SquareTerminal
            };
            let symbol = Icon::new(name)
                .size(px(size * 0.75))
                .text_color(cx.theme().muted_foreground);
            return h_flex()
                .size(px(size))
                .flex_shrink_0()
                .justify_center()
                .child(symbol)
                .into_any_element();
        }
        if let Entry::Vacant(icon) = self.icons.entry(app.id) {
            icon.insert(None);
            let wanted = app.clone();
            cx.spawn(async move |table, cx| {
                let app = wanted.clone();
                let png = cx
                    .background_spawn(async move { crate::sys::icon_png(&app.key) })
                    .await;
                table.update(cx, |table, cx| {
                    let image = png.map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                    table.delegate_mut().icons.insert(wanted.id, image);
                    cx.notify();
                })
            })
            .detach();
        }
        let place = div().size(px(size)).flex_shrink_0();
        match &self.icons[&app.id] {
            Some(image) => place
                .child(img(image.clone()).size_full())
                .into_any_element(),
            None => place.into_any_element(),
        }
    }
}

/// What is written after the name.
fn note(row: &Row) -> Option<Cow<'static, str>> {
    if row.live.is_some() {
        describe(&row.app)
    } else {
        Some(t!("closed"))
    }
}

/// The order of names regardless of case, always the same even between two equal names.
fn by_name(a: &App, b: &App) -> Ordering {
    let (a_name, b_name) = (a.name.chars(), b.name.chars());
    let order = a_name
        .flat_map(char::to_lowercase)
        .cmp(b_name.flat_map(char::to_lowercase));
    order.then(a.id.cmp(&b.id))
}

impl TableDelegate for Apps {
    fn columns_count(&self, _: &gpui_kit::App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &gpui_kit::App) -> usize {
        self.rows.len()
    }

    fn column(&self, ix: usize, _: &gpui_kit::App) -> Column {
        let (col, width) = COLUMNS[ix];
        let column = Column::new(format!("{col:?}"), col.title());
        if col != Col::App {
            return column.width(px(width)).text_right();
        }
        let others: f32 = COLUMNS.iter().map(|(_, width)| width).sum::<f32>() - width;
        column
            .width(px(width.max(self.width - others)))
            .fixed_left()
    }

    fn render_th(&mut self, ix: usize, _: &mut Window, cx: &mut TableContext) -> impl IntoElement {
        let col = COLUMNS[ix].0;
        let active = self.sort == col;
        let arrow = if self.descending {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        let card = cx.theme().group_box;
        h_flex()
            .id(("sort", ix))
            .tab_index(0)
            .role(Role::Button)
            .aria_label(format!("{}: {}", col.title(), col.help()))
            .focus_visible(|this| style::focused(this, card, cx))
            .rounded(px(4.))
            .size_full()
            .gap_1()
            .cursor_pointer()
            .justify_end()
            .text_size(px(12.))
            .text_color(if active {
                cx.theme().foreground
            } else {
                cx.theme().muted_foreground
            })
            // The arrow is on the side away from the edge the column is aligned to.
            .when(col == Col::App, |this| {
                this.flex_row_reverse().justify_start()
            })
            .when(active, |this| this.child(Icon::new(arrow).xsmall()))
            .child(col.title())
            .hover(|this| this.text_color(cx.theme().foreground))
            .tooltip(move |window, cx| Tooltip::new(&*col.help()).build(window, cx))
            .on_click(cx.listener(move |table, _, _, cx| {
                table.delegate_mut().sort_by(col);
                table.refresh(cx);
                cx.notify();
            }))
    }

    fn render_td(
        &mut self,
        row: usize,
        ix: usize,
        _: &mut Window,
        cx: &mut TableContext,
    ) -> impl IntoElement {
        let row = &self.all[self.rows[row]];
        let col = COLUMNS[ix].0;
        let muted = cx.theme().muted_foreground;
        if col == Col::App {
            let (app, open, note) = (row.app.clone(), row.live.is_some(), note(row));
            return h_flex()
                .size_full()
                .gap_2()
                .child(self.icon(&app, 20., cx))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .when(!open, |this| this.text_color(muted))
                        .child(app.name.clone()),
                )
                .when_some(note, |this, note| {
                    // Between the name and the description, the description is cut first.
                    let note = div()
                        .flex_1()
                        .min_w(px(32.))
                        .truncate()
                        .text_size(px(12.))
                        .child(note);
                    this.child(note.text_color(muted))
                })
                .into_any_element();
        }

        let text = self.text(row, col);
        let empty = text.is_empty();
        let number = |place: Div| {
            place
                .text_size(px(13.))
                .font_features(style::tabular())
                .when(empty, |this| this.text_color(muted.opacity(0.5)))
                .child(if empty { "–".to_owned() } else { text })
        };
        let cell = h_flex().size_full();
        if col != Col::Energy {
            return number(cell.justify_end()).into_any_element();
        }
        cell.gap_2()
            .child(div().flex_1().when(!empty, |this| {
                this.child(split_bar(row.energy, self.most, 4., cx))
            }))
            .child(number(div().w(px(64.)).text_right()))
            .into_any_element()
    }

    fn cell_label(&self, row: usize, ix: usize, _: &gpui_kit::App) -> Option<SharedString> {
        let (row, col) = (self.row(row)?, COLUMNS[ix].0);
        let text = self.text(row, col);
        let words = match note(row) {
            Some(note) if col == Col::App => format!("{text}, {note}"),
            _ if col == Col::App => text,
            _ if text.is_empty() => format!("{}: –", col.title()),
            _ => format!("{}: {text}", col.title()),
        };
        Some(words.into())
    }

    fn row_key(&self, row: usize, _: &gpui_kit::App) -> Option<SelectionKey> {
        self.app(row).map(|app| SelectionKey::from(u64::from(app)))
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut TableContext) -> impl IntoElement {
        let text = if self.search.is_empty() {
            t!("No app used energy in this period")
        } else {
            t!("No app matches the search")
        };
        spoken(h_flex(), "empty", text.clone())
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child(text)
    }
}

#[cfg(test)]
mod tests {
    use super::{Apps, Col};
    use crate::{
        engine::{App, Live, Row},
        sys::{Energy, Usage},
    };
    use std::sync::Arc;

    fn row(id: u32, name: &str, joules: f64, watts: Option<f64>) -> Row {
        let energy = |cpu| Energy {
            cpu,
            ..Default::default()
        };
        Row {
            app: Arc::new(App {
                id,
                key: format!("/{name}"),
                name: name.into(),
            }),
            energy: energy(joules),
            live: watts.map(|watts| Live {
                rate: Usage {
                    energy: energy(watts),
                    ..Default::default()
                },
                ..Default::default()
            }),
        }
    }

    #[test]
    fn rows_are_sorted_and_searched() {
        let mut apps = Apps::default();
        let rows = vec![
            row(1, "beta", 10., Some(0.5)),
            row(2, "Alpha", 30., Some(-0.001)),
            row(3, "gamma", 20., None),
        ];
        apps.show(rows, Some(1_000.));
        let ids = |apps: &Apps| (0..).map_while(|row| apps.app(row)).collect::<Vec<_>>();
        assert_eq!(ids(&apps), [2, 3, 1], "starts from the highest energy");
        apps.sort_by(Col::Now);
        assert_eq!(ids(&apps), [1, 2, 3], "a closed app stays at the bottom");
        apps.sort_by(Col::Now);
        assert_eq!(ids(&apps), [2, 1, 3], "the other way round too");
        apps.sort_by(Col::App);
        assert_eq!(ids(&apps), [2, 1, 3]);
        apps.search(" BET ");
        assert_eq!(ids(&apps), [1]);

        let found = apps.row(0).unwrap();
        assert_eq!(apps.text(found, Col::Now), "500.0");
        assert_eq!(apps.text(found, Col::Charge), "1.00");
        assert_eq!(
            apps.text(&apps.all[1], Col::Now),
            "",
            "never a negative value"
        );
    }
}
