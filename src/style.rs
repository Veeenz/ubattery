//! Colors and shapes shared by the whole window.

use std::sync::{Arc, LazyLock};

use gpui_kit::{
    component::{ActiveTheme as _, Theme, h_flex, v_flex},
    prelude::*,
    *,
};

use crate::sys::Energy;

fn pick(cx: &App, light: u32, dark: u32) -> Hsla {
    rgb(if cx.theme().is_dark() { dark } else { light }).into()
}

// Any two of these colors can be told apart with each of the three kinds of color blindness, and the
// four of the measured parts have a contrast of at least 3 with the card, light or dark. The gray has
// less, on purpose.
pub fn cpu(cx: &App) -> Hsla {
    pick(cx, 0x2f78ce, 0x1676d5)
}
pub fn gpu(cx: &App) -> Hsla {
    pick(cx, 0xed6c28, 0xe76624)
}
pub fn ane(cx: &App) -> Hsla {
    pick(cx, 0x17a58e, 0x00a888)
}
pub fn display(cx: &App) -> Hsla {
    pick(cx, 0x6734f0, 0x9887ef)
}
/// What no sensor attributes stays gray.
pub fn rest(cx: &App) -> Hsla {
    pick(cx, 0xb8b8c0, 0x5f5f68)
}

/// The background of the window, behind the cards.
pub fn page(cx: &App) -> Hsla {
    pick(cx, 0xf4f4f6, 0x101012)
}

pub fn apply_theme(appearance: WindowAppearance, cx: &mut App) {
    Theme::change(appearance, None, cx);
    let page = page(cx);
    let card = pick(cx, 0xffffff, 0x191919);
    let (track, chosen) = (pick(cx, 0xe6e6eb, 0x232326), pick(cx, 0xffffff, 0x48484d));
    let border = pick(cx, 0xe6e6ea, 0x2b2b2e);
    let muted_text = pick(cx, 0x6b6b73, 0x9d9da6);
    let (good, warning, critical) = (
        pick(cx, 0x0aac23, 0x0aac23),
        pick(cx, 0xfbb315, 0xfbb315),
        pick(cx, 0xdc3c3d, 0xdc3c3d),
    );
    Theme::update(cx, |theme| {
        theme.tab_bar_segmented = track;
        // Tabs use this color for the selected one.
        theme.background = chosen;
        theme.title_bar = page;
        theme.title_bar_border = page;
        theme.group_box = card;
        // Transparent, or they would cover the rounded corners of the card.
        theme.table = transparent_black();
        theme.table_head = transparent_black();
        theme.border = border;
        theme.table_row_border = border.opacity(0.6);
        theme.chart_grid = border.opacity(0.7);
        theme.muted_foreground = muted_text;
        theme.success = good;
        theme.warning = warning;
        theme.danger = critical;
    });
}

/// VoiceOver does not know what is drawn: for this element it reads `words`. If two elements of a
/// panel have the same `id`, it reads only one of them.
pub fn spoken(
    element: Div,
    id: impl Into<ElementId>,
    words: impl Into<SharedString>,
) -> Stateful<Div> {
    element.id(id).role(Role::Label).aria_label(words)
}

/// How something looks when the keyboard gets to it.
pub fn focused(style: StyleRefinement, background: Hsla, cx: &App) -> StyleRefinement {
    let ring = BoxShadow::new(px(0.), px(0.), cx.theme().ring).spread_radius(px(2.));
    // Without a background the ring would also fill the inside.
    style.bg(background).shadow(vec![ring])
}

/// Digits of the same width, for numbers in columns.
pub fn tabular() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    TABULAR.clone()
}

pub fn card(cx: &App) -> Div {
    v_flex()
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(cx.theme().border)
        .rounded(px(12.))
}

/// A line split into pieces proportional to the values.
pub fn segments(parts: impl IntoIterator<Item = (f64, Hsla)>, height: f32) -> Div {
    let parts = parts.into_iter().filter(|(value, _)| *value > 0.);
    h_flex()
        .w_full()
        .gap(px(if height > 4. { 2. } else { 1. }))
        .children(parts.map(|(value, color)| {
            // With a zero basis only the values count. If they add up to less than 1, the bar is
            // not filled.
            div()
                .h(px(height))
                .flex_basis(px(0.))
                .flex_grow((value * 1e6) as f32)
                .min_w(px(2.))
                .rounded(px(height / 2.))
                .bg(color)
        }))
}

/// A bar filled for `part`, from 0 to 1.
pub fn meter(part: f64, color: Hsla, cx: &App) -> Div {
    let bar = || div().h(px(6.)).rounded(px(3.));
    let part = part.clamp(0., 1.) as f32;
    bar()
        .bg(cx.theme().muted)
        .child(bar().w(relative(part)).bg(color))
}

/// The energy of an app split by component, as long as its share of `most`.
pub fn split_bar(energy: Energy, most: f64, height: f32, cx: &App) -> Div {
    let part = (energy.total() / most.max(f64::MIN_POSITIVE)).clamp(0., 1.) as f32;
    let parts = [
        (energy.cpu, cpu(cx)),
        (energy.gpu, gpu(cx)),
        (energy.ane, ane(cx)),
    ];
    div().w(relative(part)).child(segments(parts, height))
}

/// "4 h 30 min" with big numbers and small units on the same baseline.
pub fn figure(text: &str, size: f32, cx: &App) -> Div {
    let unit = cx.theme().muted_foreground;
    h_flex()
        .items_end()
        .gap(px(size * 0.14))
        .line_height(relative(1.))
        .children(text.split(' ').map(|word| {
            let text = div().child(word.to_owned());
            if word.starts_with(|c: char| c.is_alphabetic() || c == '%') {
                text.text_size(px(size * 0.5))
                    .pb(px(size * 0.07))
                    .text_color(unit)
            } else {
                text.text_size(px(size)).font_weight(FontWeight::SEMIBOLD)
            }
        }))
}
