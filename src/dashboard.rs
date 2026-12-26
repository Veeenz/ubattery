//! The window: power use and battery at the top, then the chosen period and the table of apps.

use std::{borrow::Cow, rc::Rc};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, Size, TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Copy, Cut, Input, InputEvent, InputState, Paste, Search, SelectAll},
        native_menu::NativeMenu,
        tab::{Tab, TabBar},
        table::{DataTable, TableEvent, TableState},
        tooltip::Tooltip,
        v_flex,
    },
    prelude::*,
    *,
};
use jiff::{Timestamp, tz::TimeZone};
use rust_i18n::t;

use crate::{
    CloseWindow, Minimize, Zoom,
    chart::{PowerChart, Series},
    describe::describe,
    engine::{Detail, Keeper, Live, Period, Process, Query, Report},
    format,
    menubar::summary,
    monitor::Monitor,
    store::{Bucket, Habits},
    style::{self, card, figure, meter, segments, split_bar, spoken},
    sys::{Battery, Energy},
    table::Apps,
};

const PERIODS: [Period; 5] = [
    Period::FiveMinutes,
    Period::Hour,
    Period::Day,
    Period::Week,
    Period::OnBattery,
];
const TOOLBAR: f32 = 52.;
/// Height of the main figure.
const HERO: f32 = 48.;
const DETAIL: f32 = 360.;
/// The least width of the window, and of the page beside the details.
pub const MIN_WIDTH: f32 = 800.;
/// The least height of the window. macOS makes it lower only where the display is.
pub const MIN_HEIGHT: f32 = 680.;
/// In a narrower window the details cover the page instead of squeezing it.
const SIDE_BY_SIDE: f32 = MIN_WIDTH + DETAIL;

actions!(ubattery, [CloseDetail]);

/// To be called once: the keys work in every window that opens.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseDetail, Some("Dashboard")),
        KeyBinding::new("cmd-f", Search, Some("Dashboard")),
    ]);
}

pub struct Dashboard {
    monitor: Entity<Monitor>,
    table: Entity<TableState<Apps>>,
    search: Entity<InputState>,
    /// Whether the battery details are open.
    battery: bool,
    /// Whether they show all the known days instead of today.
    month: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 6],
}

impl Dashboard {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        style::apply_theme(window.appearance(), cx);
        let table = cx.new(|cx| {
            TableState::new(Apps::default(), window, cx)
                .col_selectable(false)
                .col_movable(false)
                .col_resizable(false)
                .sortable(false)
                .loop_selection(false)
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Find an app")));
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.refresh(cx)),
            cx.subscribe(&table, |this, table, event, cx| {
                let app = match event {
                    TableEvent::SelectRow(row) => table.read(cx).delegate().app(*row),
                    TableEvent::ClearSelection => None,
                    _ => return,
                };
                this.ask(|query| query.app = app, cx);
            }),
            cx.subscribe(&search, |this, search, event, cx| {
                if let InputEvent::Change = event {
                    let text = search.read(cx).value();
                    this.table.update(cx, |table, cx| {
                        table.delegate_mut().search(&text);
                        table.refresh(cx);
                        cx.notify();
                    });
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                style::apply_theme(window.appearance(), cx);
            }),
            // A panel that closes may take the focus with it, and the shortcuts would stop.
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
            // Once drawn, the table of GPUI Kit keeps itself alive: at least its rows and icons go.
            cx.on_release(|this, cx| {
                this.table
                    .update(cx, |table, _| *table.delegate_mut() = Apps::default());
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            monitor,
            table,
            search,
            battery: false,
            month: false,
            focus,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let monitor = self.monitor.read(cx);
        let Some(report) = monitor.report() else {
            return;
        };
        let app = monitor.query().app;
        // The chosen app takes the place of the battery only when its details are ready.
        if report.detail.is_some() && app.is_some() {
            self.battery = false;
        }
        self.table.update(cx, |table, cx| {
            let full = report.battery.map(|battery| battery.full_wh * 3_600.);
            table.delegate_mut().show(report.rows.clone(), full);
            table.refresh(cx);
            // The details can also be opened from the menu of the icon or from an alert.
            let row = app.and_then(|app| table.delegate().row_of(app));
            if let Some(row) = row.filter(|row| table.selected_row() != Some(*row)) {
                table.set_selected_row(row, cx);
            }
        });
        cx.notify();
    }

    fn ask(&mut self, change: impl FnOnce(&mut Query), cx: &mut Context<Self>) {
        self.monitor.update(cx, |monitor, cx| {
            let mut query = monitor.query();
            change(&mut query);
            if query != monitor.query() {
                monitor.ask(query, cx);
            }
        });
    }

    fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.battery = false;
        self.table.update(cx, |table, cx| table.clear_selection(cx));
        cx.notify();
    }

    fn toolbar(&self, period: Period, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The bar drags the window, these controls do not.
        let control = || {
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .occlude()
        };
        let selected = PERIODS
            .iter()
            .position(|p| *p == period)
            .unwrap_or_default();
        TitleBar::new().h(px(TOOLBAR)).bg(style::page(cx)).child(
            h_flex()
                .size_full()
                .pl_2()
                .pr_4()
                .gap_4()
                .child(
                    // As wide as the search, so the tabs stay in the middle. In a narrow window
                    // the empty space here goes first, then the search shrinks.
                    div()
                        .flex_1()
                        .flex_basis(px(140.))
                        .flex_shrink(1e6)
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("µBattery"),
                )
                .child(
                    control().child(
                        TabBar::new("period")
                            .segmented()
                            .small()
                            .selected_index(selected)
                            .children(PERIODS.map(|period| Tab::new().label(tab(period)).px_3()))
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                let period = PERIODS[*ix];
                                this.ask(|query| query.period = period, cx);
                            })),
                    ),
                )
                .child(
                    h_flex().flex_1().flex_basis(px(140.)).justify_end().child(
                        control().w_full().max_w(px(220.)).child(
                            Input::new(&self.search)
                                .small()
                                .bg(cx.theme().group_box)
                                // The button that gpui-component has for this has no Italian name.
                                .when(!self.search.read(cx).value().is_empty(), |this| {
                                    this.suffix(
                                        Button::new("clear-search")
                                            .text()
                                            .xsmall()
                                            .icon(IconName::Close)
                                            .accessibility_label(t!("Clear search"))
                                            .tab_stop(false)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.search.update(cx, |search, cx| {
                                                    search.clean(window, cx);
                                                    search.focus(window, cx);
                                                });
                                            })),
                                    )
                                })
                                .context_menu({
                                    // A field that holds itself would never go away.
                                    let search = self.search.downgrade();
                                    move |menu, _, cx| {
                                        let selected =
                                            search.read_with(cx, |search, _| search.is_copyable());
                                        edit_menu(menu, selected.unwrap_or_default())
                                    }
                                })
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    ),
                ),
        )
    }
}

/// The right-click menu of the search: the one that gpui-component has is not in Italian.
fn edit_menu(menu: NativeMenu, selected: bool) -> NativeMenu {
    menu.menu_with_disabled(t!("Cut"), !selected, Box::new(Cut))
        .menu_with_disabled(t!("Copy"), !selected, Box::new(Copy))
        .menu(t!("Paste"), Box::new(Paste))
        .separator()
        .menu(t!("Select All"), Box::new(SelectAll))
}

/// A line of small text.
fn note(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    spoken(div().text_size(px(12.)), text.clone(), text.clone()).child(text)
}

/// A card with a title, a figure and a note. All the figures sit on the same line.
fn tile(
    title: impl Into<SharedString>,
    value: impl IntoElement,
    note: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let small = || {
        div()
            .truncate()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
    };
    card(cx)
        .flex_1()
        .min_w_0()
        .p_4()
        .gap_2()
        .child(small().child(title.into()))
        .child(h_flex().h(px(HERO)).items_end().child(value))
        .child(small().child(note.into()))
}

/// A secondary figure, raised just enough to line up with the main one.
fn side_figure(text: &str, cx: &App) -> Div {
    figure(text, 28., cx).pb(px((HERO - 28.) * 0.145))
}

fn battery_state(battery: Battery) -> (Cow<'static, str>, IconName) {
    match (battery.charging, battery.plugged) {
        (true, _) => (t!("Charging"), IconName::BatteryCharging),
        (_, true) => (t!("Plugged in"), IconName::BatteryFull),
        _ if battery.percent <= 20. => (t!("Low"), IconName::BatteryWarning),
        _ => (t!("In use"), IconName::BatteryMedium),
    }
}

fn charge_tile(battery: Battery, cx: &App) -> Div {
    let color = match battery.percent {
        _ if battery.charging => cx.theme().success,
        p if p <= 10. => cx.theme().danger,
        p if p <= 20. => cx.theme().warning,
        _ => cx.theme().success,
    };
    let (state, _) = battery_state(battery);
    let meter = meter(battery.percent / 100., color, cx);
    let state = div()
        .truncate()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(state);
    let percent = side_figure(&format!("{} %", format::number(battery.percent, 0)), cx);
    let value = h_flex().w_full().items_end().gap_3().child(percent).child(
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .pb(px(7.))
            .child(state)
            .child(meter),
    );
    let note = t!(
        "%{part} of %{whole}",
        part = format::number(battery.remaining_wh, 1),
        whole = format!("{} Wh", format::number(battery.full_wh, 1))
    );
    tile(t!("Battery"), value, note, cx)
}

fn time_tile(battery: Battery, left: Option<f64>, cx: &App) -> Div {
    let secs = |minutes: Option<f64>| minutes.map(|minutes| minutes * 60.);
    let (full, empty) = (
        secs(battery.minutes_to_full),
        secs(battery.minutes_to_empty),
    );
    let (secs, note) = match left {
        _ if battery.charging && full.is_some() => (full, t!("Estimated by macOS")),
        Some(_) if battery.plugged => (left, t!("If you unplug it now")),
        Some(_) => (left, t!("At the 5-min average")),
        None if empty.is_some() => (empty, t!("Estimated by macOS")),
        None => (None, t!("Measuring the average…")),
    };
    let title = if battery.charging && full.is_some() {
        t!("Full charge in")
    } else {
        t!("Time remaining")
    };
    let value = secs.map_or("–".into(), format::duration);
    tile(title, side_figure(&value, cx), note, cx)
}

/// The text in the tab of a period.
fn tab(period: Period) -> Cow<'static, str> {
    match period {
        Period::FiveMinutes => "5 min".into(),
        Period::Hour => t!("1 hour"),
        Period::Day => t!("24 hours"),
        Period::Week => t!("7 days"),
        Period::OnBattery => t!("On battery"),
    }
}

pub fn period_name(report: &Report) -> Cow<'static, str> {
    match report.query.period {
        Period::FiveMinutes => t!("Last 5 minutes"),
        Period::Hour => t!("Last hour"),
        Period::Day => t!("Last 24 hours"),
        Period::Week => t!("Last 7 days"),
        Period::OnBattery if report.battery.is_some_and(|b| !b.plugged) => t!("Since unplugged"),
        Period::OnBattery => t!("Last time on battery"),
    }
}

/// "for 16 h 5 min"
pub fn held_for(keeper: &Keeper, report: &Report) -> String {
    let time = format::duration((report.at - keeper.since) as f64);
    t!("for %{time}", time = time).into()
}

/// Who keeps the Mac from going to sleep by itself, and for how long.
pub fn keepers(report: &Report) -> String {
    let keepers = report.awake.iter();
    let keepers: Vec<String> = keepers
        .map(|keeper| format!("{keeper} {}", held_for(keeper, report)))
        .collect();
    match &keepers[..] {
        [] => t!("No app is keeping the Mac awake"),
        [one] => t!("Keeping the Mac awake: %{app}", app = one),
        many => t!("Keeping the Mac awake: %{apps}", apps = many.join(", ")),
    }
    .into()
}

fn swatch(color: Hsla) -> Div {
    div().size(px(8.)).flex_shrink_0().rounded(px(2.)).bg(color)
}

/// A legend entry with the energy and its share of the total.
fn legend(name: SharedString, color: Hsla, joules: f64, total: f64, cx: &App) -> Stateful<Div> {
    let energy = format::energy(joules);
    // macOS can take back CPU energy: the total is then lower than its parts, or negative.
    let share = format::percent((joules / total.max(f64::MIN_POSITIVE)).min(1.), 0);
    let words = format!("{name}: {energy}, {share}");
    spoken(h_flex(), format!("legend {name}"), words)
        .gap_1p5()
        .text_size(px(12.))
        .child(swatch(color))
        .child(div().text_color(cx.theme().muted_foreground).child(name))
        .child(div().font_weight(FontWeight::MEDIUM).child(energy))
        .child(div().text_color(cx.theme().muted_foreground).child(share))
}

/// Where the energy goes, in the order the chart stacks it.
#[derive(Clone, Copy)]
enum Part {
    Cpu,
    Gpu,
    NeuralEngine,
    Display,
    /// What no sensor attributes.
    Rest,
}

impl Part {
    fn joules(self, of: &Bucket) -> f64 {
        let joules = match self {
            Self::Cpu => of.apps.cpu,
            Self::Gpu => of.apps.gpu,
            Self::NeuralEngine => of.apps.ane,
            Self::Display => of.display,
            Self::Rest => of.system - of.display - of.apps.total(),
        };
        joules.max(0.)
    }

    fn series(self, total: &Bucket, cx: &App) -> Series {
        let (name, color) = match self {
            Self::Cpu => ("CPU".into(), style::cpu(cx)),
            Self::Gpu => ("GPU".into(), style::gpu(cx)),
            Self::NeuralEngine => (t!("Neural Engine"), style::ane(cx)),
            Self::Display => (t!("Display"), style::display(cx)),
            Self::Rest if total.display > 0. => (t!("Other hardware"), style::rest(cx)),
            Self::Rest => (t!("Display and other hardware"), style::rest(cx)),
        };
        let name = name.into();
        Series { name, color }
    }
}

/// The parts of what apps use: those without a value are left out, except the CPU.
fn app_parts(total: &Bucket) -> Vec<Part> {
    let mut parts = vec![Part::Cpu];
    let others = [Part::Gpu, Part::NeuralEngine];
    parts.extend(others.into_iter().filter(|part| part.joules(total) > 0.));
    parts
}

/// The average watts of every part in a slice of time; `None` if the Mac was not measured.
fn column(parts: &[Part], bucket: &Bucket) -> Option<Vec<f64>> {
    let watts = parts.iter().map(|part| part.joules(bucket) / bucket.secs);
    (bucket.secs > 0.).then(|| watts.collect())
}

fn period_card(report: &Report, chart_height: Option<f32>, cx: &App) -> Div {
    let card = card(cx).p_4().gap_3();
    let muted = cx.theme().muted_foreground;
    let title = div()
        .text_size(px(12.))
        .text_color(muted)
        .child(period_name(report));
    let Some(window) = report.window else {
        let never = t!("µBattery has not measured the Mac on battery in the last 7 days");
        return card.child(title).child(
            spoken(div(), "never", never.clone())
                .when_some(chart_height, |this, height| this.h(px(height)))
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child(never),
        );
    };
    let total = report.total();
    let mut parts = app_parts(&total);
    if total.display > 0. {
        parts.push(Part::Display);
    }
    parts.push(Part::Rest);
    let series: Vec<_> = parts.iter().map(|part| part.series(&total, cx)).collect();

    let mut facts = Vec::new();
    if let Some(battery) = report.battery {
        let charges = total.system / 3_600. / battery.full_wh;
        facts.push(if charges < 1. {
            let percent = format::percent(charges, 1);
            t!("%{percent} of a full charge", percent = percent)
        } else {
            t!("%{n} full charges", n = format::number(charges, 1))
        });
    }
    let average = format::watts(total.system / total.secs.max(1.));
    facts.push(t!("%{power} on average", power = average));
    let measured = format::usage(total.secs);
    facts.push(t!("measured for %{time}", time = measured));
    let energy = format::energy(total.system);
    let words = format!("{}: {energy}, {}", period_name(report), facts.join(", "));

    let columns = report.buckets.iter().map(|bucket| column(&parts, bucket));
    let chart = PowerChart {
        id: "power".into(),
        label: t!(
            "Average power over time, %{period}",
            period = period_name(report)
        )
        .into(),
        generation: report.query.period as u64,
        window,
        offset: report.offset,
        series: series.clone(),
        columns: columns.collect(),
        appeared: 1.,
        hovered: None,
    };
    card.child(
        spoken(h_flex(), "total", words)
            .items_end()
            .justify_between()
            .child(
                v_flex()
                    .gap_2()
                    .child(title)
                    .child(figure(&energy, 28., cx)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(facts.join(" · ")),
            ),
    )
    .child(segments(
        parts
            .iter()
            .zip(&series)
            .map(|(part, series)| (part.joules(&total), series.color)),
        8.,
    ))
    .child(
        h_flex()
            .flex_wrap()
            .gap_x_5()
            .gap_y_1()
            .children(parts.iter().zip(&series).map(|(part, series)| {
                let name = match part {
                    Part::Cpu => t!("Apps · CPU").into(),
                    Part::Gpu => t!("Apps · GPU").into(),
                    _ => series.name.clone(),
                };
                legend(name, series.color, part.joules(&total), total.system, cx)
            })),
    )
    .children(chart_height.map(|height| div().h(px(height)).child(chart)))
}

/// A line of the details: label on the left, value on the right.
fn fact(label: impl Into<SharedString>, value: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let (label, value) = (label.into(), value.into());
    let words = format!("{label}: {value}");
    spoken(h_flex(), format!("fact {label}"), words)
        .justify_between()
        .text_size(px(13.))
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(div().font_features(style::tabular()).child(value))
}

/// A part of the time: how long, its share of the total and a bar that shows it.
fn share(label: Cow<'static, str>, secs: f64, total: f64, cx: &App) -> Div {
    let part = secs / total.max(1.);
    let value = if secs > 0. {
        format!("{} · {}", format::usage(secs), format::percent(part, 1))
    } else {
        t!("never").into()
    };
    let color = cx.theme().foreground.opacity(0.7);
    v_flex()
        .gap_1p5()
        .child(fact(label, value, cx))
        .child(meter(part, color, cx))
}

/// One of the figures at the top of the details.
fn stat(
    label: Cow<'static, str>,
    value: Option<String>,
    note: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let small = || {
        div()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
    };
    let (label, note) = (SharedString::from(label), note.into());
    let value = value.unwrap_or("–".into());
    let words = format!("{label}: {value} {note}");
    spoken(v_flex(), format!("stat {label}"), words)
        .flex_1()
        .gap_1p5()
        .child(small().child(label))
        .child(figure(&value, 22., cx))
        .child(small().child(note))
}

/// The title of a side panel.
fn heading(title: impl Into<SharedString>) -> Stateful<Div> {
    section(title).truncate().text_size(px(15.))
}

/// A panel on the right of the page.
fn side(id: &'static str, content: Div, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(DETAIL))
        .h_full()
        .flex_shrink_0()
        .overflow_y_scroll()
        .border_l_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().group_box)
        .child(content.p_4().gap_5())
}

fn section(title: impl Into<SharedString>) -> Stateful<Div> {
    note(title)
        .role(Role::Heading)
        .font_weight(FontWeight::SEMIBOLD)
}

/// Name, PID, power and energy of a process, or the titles of the columns.
fn process_row(name: impl IntoElement, pid: String, now: String, total: String, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let value = |text: String, width| {
        let value = div().w(px(width)).flex_shrink_0().text_right();
        let value = value.whitespace_nowrap().font_features(style::tabular());
        value.child(text)
    };
    h_flex()
        .gap_2()
        .text_size(px(12.))
        .child(div().flex_1().min_w_0().child(name))
        .child(value(pid, 40.).text_color(muted))
        .child(value(now, 52.))
        .child(value(total, 58.).text_color(muted))
}

fn processes(top: &[Process], count: usize, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let hidden = count.saturating_sub(top.len());
    let titles = ["PID".into(), t!("Now"), t!("Lifetime")].map(Cow::into_owned);
    let [pid, now, total] = titles.clone();
    v_flex()
        .gap_1p5()
        .child(
            process_row(section(t!("Processes (CPU only)")), pid, now, total, cx).text_color(muted),
        )
        .children(top.iter().map(|process| {
            let text = |value: Option<String>| value.unwrap_or("–".into());
            let full: SharedString = process.name.clone().into();
            let pid = process.pid.to_string();
            let now = text(process.power.map(|watts| format::watts(watts.max(0.))));
            let total = text(process.energy.map(format::energy));
            let [pid_title, now_title, total_title] = &titles;
            let words =
                format!("{full}, {pid_title} {pid}, {now_title}: {now}, {total_title}: {total}");
            let name = spoken(div(), ("process", process.pid as u64), words)
                .overflow_hidden()
                .whitespace_nowrap()
                // The helpers of an app often differ only at the end.
                .text_ellipsis_middle()
                .child(full.clone())
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx));
            process_row(name, pid, now, total, cx)
        }))
        .when(hidden > 0, |this| {
            this.child(note(t!("and %{n} more", n = hidden)).text_color(muted))
        })
        .when(top.iter().all(|process| process.energy.is_none()), |this| {
            let hidden = t!("macOS hides the energy of each system process");
            this.child(note(hidden).text_color(muted))
        })
}

/// A group of facts, under its title.
fn facts(title: impl Into<SharedString>) -> Div {
    v_flex().gap_1p5().child(section(title))
}

fn mah(value: f64) -> String {
    format!("{} mAh", format::number(value, 0))
}

/// "30 days": how far back the habits go.
fn days(habits: Habits) -> Cow<'static, str> {
    t!("%{n} days", n = format::number(habits.days, 0))
}

/// What the battery is doing.
fn battery_now(battery: Battery, report: &Report, cx: &App) -> Div {
    let (label, minutes) = if battery.charging {
        (t!("Full charge in"), battery.minutes_to_full)
    } else {
        (t!("Time remaining (macOS)"), battery.minutes_to_empty)
    };
    let left = t!(
        "%{part} of %{whole}",
        part = format::number(battery.remaining_mah, 0),
        whole = mah(battery.full_mah)
    );
    facts(t!("Now"))
        .child(fact(
            t!("Raw charge"),
            format::percent(battery.remaining_mah / battery.full_mah, 1),
            cx,
        ))
        .child(fact(t!("Capacity"), left, cx))
        .children(minutes.map(|minutes| fact(label, format::duration(minutes * 60.), cx)))
        .child(fact(t!("Power"), format::watts(battery.watts()), cx))
        .child(fact(
            t!("Current"),
            format!("{} mA", format::number(battery.amps * 1e3, 0)),
            cx,
        ))
        .child(fact(
            t!("Voltage"),
            format!("{} V", format::number(battery.volts, 2)),
            cx,
        ))
        .children(battery.celsius.map(|celsius| {
            fact(
                t!("Temperature"),
                format!("{} °C", format::number(celsius, 1)),
                cx,
            )
        }))
        .children(battery.read_at.map(|at| {
            fact(
                t!("Last reading"),
                format::clock(at, report.offset, true),
                cx,
            )
        }))
}

/// How long to use the battery every day to keep it healthy, and how today is going.
fn advice(report: &Report, cx: &App) -> Option<Div> {
    let (habits, muted) = (report.habits, cx.theme().muted_foreground);
    report.advised_secs().map(|advised| {
        let missing = advised - habits.today.states[0];
        let (mark, color, outcome) = if missing <= 0. {
            (
                IconName::CircleCheck,
                cx.theme().success,
                t!("Reached: plug it in whenever you like"),
            )
        } else {
            let missing = format::duration(missing);
            (
                IconName::Info,
                muted,
                t!("%{time} more on battery today", time = missing),
            )
        };
        let average = habits.month.states[0] / habits.days;
        facts(t!("Recommended time on battery"))
            .child(fact(t!("Per day"), format::duration(advised), cx))
            .when(habits.days > 1., |this| {
                let label = t!("Your average over %{days}", days = days(habits));
                this.child(fact(label, format::duration(average), cx))
            })
            .child(
                spoken(h_flex(), "outcome", outcome.clone())
                    .gap_1p5()
                    .text_size(px(13.))
                    .child(Icon::new(mark).small().text_color(color))
                    .child(outcome),
            )
            .child(note(t!("Enough to use one full charge a month")).text_color(muted))
    })
}

/// How much the battery has aged.
fn battery_health(battery: Battery, report: &Report, cx: &App) -> Div {
    let cycles = format::number(battery.cycles, 0);
    let cycles = match battery.design_cycles {
        Some(design) => t!(
            "%{part} of %{whole}",
            part = cycles,
            whole = format::number(design, 0)
        ),
        None => cycles.into(),
    };
    let today = report
        .offset
        .to_datetime(Timestamp::from_second(report.at).unwrap_or_default());
    facts(t!("Health"))
        .child(fact(
            t!("Raw capacity"),
            format::percent(battery.full_mah / battery.design_mah, 1),
            cx,
        ))
        .child(fact(t!("Design capacity"), mah(battery.design_mah), cx))
        .child(fact(t!("Charge cycles"), cycles, cx))
        .when_some(battery.made, |this, made| {
            let age = format::age(made, today.date());
            this.child(fact(t!("Made on"), format::date(made), cx))
                .child(fact(t!("Age"), age, cx))
        })
}

/// The main figures of an app.
fn stats(detail: &Detail, report: &Report, cx: &App) -> Div {
    let (live, energy) = (detail.row.live, detail.row.energy);
    let joules = |energy: Energy| format::energy(energy.total().max(0.));
    let share = report.battery.map_or(String::new(), |battery| {
        let part = energy.total() / 3_600. / battery.full_wh;
        t!("%{percent} of charge", percent = format::percent(part, 2)).into()
    });
    let stats = h_flex().items_start().gap_3();
    match live {
        Some(live) => {
            let watts = live.rate.energy.total().max(0.);
            let of_mac = format::percent(watts / report.now.system, 0);
            let of_mac = t!("%{percent} of the total", percent = of_mac);
            let open = format::usage(live.since_open.open_secs);
            let open = t!("in %{time}", time = open);
            stats
                .child(stat(t!("Now"), Some(format::watts(watts)), of_mac, cx))
                .child(stat(t!("In this period"), Some(joules(energy)), share, cx))
                .child(stat(
                    t!("Since launch"),
                    Some(joules(live.since_open.energy)),
                    open,
                    cx,
                ))
        }
        None => stats
            .child(stat(t!("Now"), None, t!("The app is closed"), cx))
            .child(stat(t!("In this period"), Some(joules(energy)), share, cx)),
    }
}

/// What an app used in the period: its parts and the chart.
fn app_period(detail: &Detail, report: &Report, cx: &App) -> Div {
    let (app, energy) = (&detail.row.app, detail.row.energy);
    let used = Bucket {
        apps: energy,
        ..Default::default()
    };
    let parts = app_parts(&used);
    let series: Vec<_> = parts.iter().map(|part| part.series(&used, cx)).collect();
    let slices = detail.buckets.iter().zip(&report.buckets);
    let columns = slices.map(|(energy, bucket)| {
        let bucket = Bucket {
            apps: *energy,
            ..*bucket
        };
        column(&parts, &bucket)
    });
    let chart = report.window.map(|window| PowerChart {
        id: "app-power".into(),
        label: t!("Average power of %{app} over time", app = app.name).into(),
        generation: u64::from(app.id) << 8 | report.query.period as u64,
        window,
        offset: report.offset,
        series: series.clone(),
        columns: columns.collect(),
        appeared: 1.,
        hovered: None,
    });
    let total = energy.total();
    v_flex()
        .gap_2p5()
        .child(section(period_name(report)))
        .child(split_bar(energy, total, 8., cx))
        .child(
            h_flex()
                .flex_wrap()
                .gap_x_4()
                .gap_y_1()
                .children(parts.iter().zip(&series).map(|(part, series)| {
                    let joules = part.joules(&used);
                    legend(series.name.clone(), series.color, joules, total, cx)
                })),
        )
        .children(chart.map(|chart| div().h(px(130.)).child(chart)))
}

/// What an open app is doing.
fn activity(detail: &Detail, live: Live, report: &Report, cx: &App) -> Div {
    let rate = live.rate;
    let per_second = |amount: String| t!("%{amount} per second", amount = amount);
    let wakeups = per_second(format::number(rate.wakeups, 0));
    let disk = per_second(format::bytes(rate.disk_bytes));
    let keeper = report
        .awake
        .iter()
        .find(|keeper| keeper.app == detail.row.app);
    let awake = keeper.map(|keeper| fact(t!("Keeps the Mac awake"), held_for(keeper, report), cx));
    facts(t!("Activity now"))
        .child(fact("CPU", format::percent(rate.cpu_secs, 1), cx))
        .child(fact("GPU", format::percent(rate.gpu_secs, 1), cx))
        .child(fact(t!("CPU wakeups"), wakeups, cx))
        .child(fact(t!("Disk reads and writes"), disk, cx))
        .child(fact(t!("Memory"), format::bytes(rate.memory), cx))
        .children(awake)
}

/// Why the history is not being saved.
fn warning(problem: &str, cx: &App) -> Stateful<Div> {
    let words = t!(
        "The history is not being saved: %{problem}",
        problem = problem
    );
    spoken(h_flex(), "problem", words.clone())
        .gap_2()
        .text_size(px(12.))
        .child(
            Icon::new(IconName::CircleAlert)
                .small()
                .text_color(cx.theme().warning),
        )
        .child(words)
}

/// The line at the bottom: what keeps the Mac awake.
fn footer(report: &Report, cx: &App) -> Stateful<Div> {
    let awake: SharedString = keepers(report).into();
    let mark = if report.awake.is_empty() {
        IconName::Moon
    } else {
        IconName::Sun
    };
    spoken(h_flex(), "awake", awake.clone())
        .gap_2()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(mark).small())
        .child(div().min_w_0().truncate().child(awake.clone()))
        .tooltip(move |window, cx| Tooltip::new(awake.clone()).build(window, cx))
}

impl Dashboard {
    fn tiles(&self, report: &Report, cx: &mut Context<Self>) -> Div {
        let average = match report.recent_watts.map(format::watts) {
            Some(power) => t!("5-minute average: %{power}", power = power),
            None => t!("Measuring the average…"),
        };
        let (title, now) = (t!("Power use now"), format::watts(report.now.system));
        let words = format!("{title}: {now}. {average}");
        let power = tile(title, figure(&now, HERO, cx), average, cx);
        let row = h_flex()
            .items_stretch()
            .gap_3()
            .child(spoken(power, "power-now", words));
        let Some(battery) = report.battery else {
            return row;
        };
        let health = side_figure(&format!("{} %", format::number(battery.health, 0)), cx);
        let cycles = t!("Charge cycles: %{n}", n = format::number(battery.cycles, 0));
        let words = [
            t!("Battery details").into_owned(),
            summary(report).swap_remove(0),
            format!(
                "{} {}%",
                t!("Battery health"),
                format::number(battery.health, 0)
            ),
            cycles.clone().into_owned(),
        ];
        let tiles = [
            charge_tile(battery, cx),
            time_tile(battery, report.left_secs(), cx),
            tile(t!("Battery health"), health, cycles, cx),
        ];
        // Together they are a button that opens the battery details.
        let (muted, page) = (cx.theme().muted_foreground, style::page(cx));
        let tiles = tiles.map(|tile| {
            let arrow = Icon::new(IconName::ChevronRight).xsmall().text_color(muted);
            tile.relative()
                .group_hover("battery", |style| style.border_color(muted.opacity(0.5)))
                .child(arrow.absolute().top(px(20.)).right_3())
        });
        row.child(
            h_flex()
                .id("battery")
                .group("battery")
                .tab_index(0)
                .role(Role::Button)
                .aria_label(words.join(". "))
                .aria_expanded(self.battery)
                .flex_basis(px(0.))
                .flex_grow(3.)
                .min_w_0()
                .items_stretch()
                .gap_3()
                .rounded(px(12.))
                .focus_visible(|this| style::focused(this, page, cx))
                .on_click(cx.listener(|this, _, _, cx| {
                    let open = !this.battery;
                    this.close_detail(cx);
                    this.battery = open;
                }))
                .children(tiles),
        )
    }

    /// The top of a side panel, with the button that closes it.
    fn header(&self, icon: impl IntoElement, text: Div, cx: &mut Context<Self>) -> Div {
        h_flex()
            .items_start()
            .gap_3()
            .child(icon)
            .child(text.flex_1().min_w_0())
            .child(
                Button::new("close-detail")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .accessibility_label(t!("Close details"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_detail(cx))),
            )
    }

    /// How the battery is used, today or in all the known days.
    fn battery_use(&self, habits: Habits, cx: &mut Context<Self>) -> Div {
        let periods = (habits.days > 1.).then(|| {
            let labels = [t!("Today"), days(habits)];
            TabBar::new("habits")
                .segmented()
                .small()
                .selected_index(self.month.into())
                .children(labels.map(|label| Tab::new().label(label).flex_1()))
                .on_click(cx.listener(|this, ix: &usize, _, cx| {
                    this.month = *ix == 1;
                    cx.notify();
                }))
        });
        let used = if self.month {
            habits.month
        } else {
            habits.today
        };
        let total = used.states.iter().sum();
        let shares = |title, labels: [Cow<'static, str>; 3], secs: [f64; 3]| {
            let rows = labels.into_iter().zip(secs);
            let rows = rows.map(|(label, secs)| share(label, secs, total, cx));
            v_flex().gap_2p5().child(section(title)).children(rows)
        };
        let levels = [t!("Below 40%"), t!("40 to 80%"), t!("Above 80%")];
        let states = [
            t!("On battery"),
            t!("Charging"),
            t!("Plugged in, not charging"),
        ];
        v_flex()
            .gap_4()
            .children(periods)
            .child(shares(t!("Charge level"), levels, used.levels))
            .child(shares(t!("Time in use"), states, used.states).child(fact(
                t!("Total time awake"),
                format::usage(total),
                cx,
            )))
    }

    /// All that is known about the battery and how it is used.
    fn battery_detail(
        &self,
        battery: Battery,
        report: &Report,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (state, icon) = battery_state(battery);
        let icon = h_flex()
            .size(px(40.))
            .flex_shrink_0()
            .justify_center()
            .rounded(px(10.))
            .bg(cx.theme().muted)
            .child(Icon::new(icon).size_5());
        let charged = report.habits.last_charge.filter(|_| !battery.plugged);
        let charged = charged.map(|(at, percent)| {
            note(t!(
                "Last charge: %{percent}, %{moment}",
                percent = format::percent(percent / 100., 0),
                moment = format::moment(at, report.at, &TimeZone::system())
            ))
            .text_color(cx.theme().muted_foreground)
        });
        let title = v_flex()
            .child(heading(t!("Battery")))
            .child(note(state))
            .children(charged);

        let content = v_flex()
            .child(self.header(icon, title, cx))
            .child(battery_now(battery, report, cx))
            .child(self.battery_use(report.habits, cx))
            .children(advice(report, cx))
            .child(battery_health(battery, report, cx));
        side("battery-detail", content, cx)
    }

    /// The details of the chosen app.
    fn detail(&self, detail: &Detail, report: &Report, cx: &mut Context<Self>) -> Stateful<Div> {
        let app = &detail.row.app;
        let icon = self
            .table
            .update(cx, |table, cx| table.delegate_mut().icon(app, 40., cx));
        let muted = cx.theme().muted_foreground;
        let key: SharedString = app.key.clone().into();
        let title = v_flex()
            .child(heading(app.name.clone()))
            .children(describe(app).map(note))
            .child(
                // Not a `note`: without a folder, as in kernel_task, this is the name again.
                spoken(div(), "path", key.clone())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(key.clone())
                    .tooltip(move |window, cx| Tooltip::new(key.clone()).build(window, cx)),
            );
        let content = v_flex()
            .child(self.header(icon, title, cx))
            .child(stats(detail, report, cx))
            .child(app_period(detail, report, cx))
            .when_some(detail.row.live, |this, live| {
                this.child(activity(detail, live, report, cx))
                    .child(processes(&detail.processes, live.processes, cx))
            });
        side("detail", content, cx)
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let period = self.monitor.read(cx).query().period;
        let report: Option<Rc<Report>> = self.monitor.read(cx).report();
        let toolbar = self.toolbar(period, cx);
        let page = v_flex()
            .size_full()
            .key_context("Dashboard")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseDetail, _, cx| this.close_detail(cx)))
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                this.search
                    .update(cx, |search, cx| search.focus(window, cx));
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .bg(style::page(cx))
            .text_color(cx.theme().foreground)
            .child(toolbar);
        let Some(report) = report else {
            let wait = t!("Taking the first reading…");
            return page.child(
                spoken(div(), "wait", wait.clone())
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(wait),
            );
        };

        let view = window.viewport_size();
        let beside = view.width >= px(SIDE_BY_SIDE);
        let detail = match (&report.detail, report.battery) {
            (Some(detail), _) => Some(self.detail(detail, &report, cx)),
            (None, Some(battery)) if self.battery => {
                Some(self.battery_detail(battery, &report, cx))
            }
            _ => None,
        };
        let detail = detail.map(|panel| {
            if beside {
                return panel;
            }
            panel.absolute().top_0().right_0().occlude().shadow_lg()
        });
        // Margins and borders of the card around the table.
        let taken = 34.
            + if beside && detail.is_some() {
                DETAIL
            } else {
                0.
            };
        self.table.update(cx, |table, cx| {
            let width = f32::from(view.width) - taken;
            if table.delegate().width != width {
                table.delegate_mut().width = width;
                table.refresh(cx);
            }
        });
        // On a low display the chart would leave no room for the apps.
        let chart_height =
            (view.height >= px(MIN_HEIGHT)).then(|| (f32::from(view.height) * 0.175).min(170.));
        let table = DataTable::new(&self.table)
            .bordered(false)
            .with_size(Size::Size(px(36.)))
            .accessibility_label(t!("Energy used by apps"));
        let main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_3()
            .px_4()
            .pb_3()
            .children(report.problem.as_ref().map(|problem| warning(problem, cx)))
            .child(self.tiles(&report, cx))
            .child(period_card(&report, chart_height, cx))
            .child(card(cx).flex_1().min_h_0().overflow_hidden().child(table))
            .child(footer(&report, cx));
        page.child(
            h_flex()
                .relative()
                .flex_1()
                .min_h_0()
                .child(main)
                .children(detail),
        )
    }
}
