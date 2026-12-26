//! Stacked columns over time: the average power of each slice.

use gpui_kit::{
    component::{
        ActiveTheme as _,
        plot::{
            Grid, IntoPlot, Plot, PlotAppear, PlotHover, TooltipState,
            label::{PlotLabel, Text},
            tooltip::{CrossLine, Tooltip},
        },
    },
    *,
};
use jiff::tz::Offset;
use rust_i18n::t;

use crate::{format, store};

/// Room for the labels in watts: fixed, so the chart does not move when the scale changes.
const LEFT: f32 = 48.;
const BOTTOM: f32 = 22.;
const TOP: f32 = 8.;
const TEXT: f32 = 11.;
const GAP: f32 = 2.;

#[derive(Clone)]
pub struct Series {
    pub name: SharedString,
    pub color: Hsla,
}

#[derive(IntoPlot)]
pub struct PowerChart {
    pub id: ElementId,
    pub label: SharedString,
    /// When it changes, the columns grow from zero again.
    pub generation: u64,
    pub window: store::Window,
    pub offset: Offset,
    /// From the bottom up.
    pub series: Vec<Series>,
    /// Watts of every series in each slice; `None` where the Mac was not measured.
    pub columns: Vec<Option<Vec<f64>>>,
    pub appeared: f32,
    pub hovered: Option<f32>,
}

impl PowerChart {
    /// The area of the columns, relative to the element.
    fn area(size: Size<Pixels>) -> Bounds<f32> {
        let (width, height) = (
            size.width.as_f32() - LEFT,
            size.height.as_f32() - TOP - BOTTOM,
        );
        Bounds {
            origin: point(LEFT, TOP),
            size: gpui_kit::size(width.max(1.), height.max(1.)),
        }
    }

    fn band(&self, area: Bounds<f32>) -> f32 {
        area.size.width / self.window.count().max(1) as f32
    }

    /// "Thu 24, 14:00 – 14:30"
    fn span(&self, ix: usize) -> String {
        let store::Window { step, end, start } = self.window;
        let from = start + ix as i64 * step;
        let clock = |secs| format::clock(secs, self.offset, step < 60);
        let day = if end - start > 43_200 {
            format::day(from, self.offset) + ", "
        } else {
            String::new()
        };
        format!("{day}{} – {}", clock(from), clock(end.min(from + step)))
    }
}

/// A round step and how many of them reach `max`: four at most. The labels cannot tell apart steps
/// under 0.1 mW.
fn nice_scale(max: f64) -> (f64, usize) {
    let rough = max.max(4e-4) / 4.;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = [1., 2., 5., 10.]
        .map(|m| m * magnitude)
        .into_iter()
        .find(|s| *s >= rough * 0.9999);
    let step = step.unwrap_or(magnitude * 10.);
    (step, ((max / step - 1e-6).ceil() as usize).max(1))
}

/// Seconds between two times on the axis, so that the labels do not touch.
fn label_step(span: i64, width: f32) -> i64 {
    let most = (width / 76.).max(1.) as i64;
    [
        60, 300, 600, 900, 1_800, 3_600, 7_200, 10_800, 21_600, 43_200, 86_400, 172_800,
    ]
    .into_iter()
    .find(|step| span / step <= most)
    .unwrap_or(604_800)
}

impl Plot for PowerChart {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let area = Self::area(bounds.size);
        let (left, base) = (area.origin.x, area.origin.y + area.size.height);
        let (muted, grid) = (cx.theme().muted_foreground, cx.theme().chart_grid);
        let sum = |column: &Vec<f64>| column.iter().sum::<f64>();
        let max = self.columns.iter().flatten().map(sum).fold(0., f64::max);
        let (step, steps) = nice_scale(max);
        let height = |watts: f64| (watts / (step * steps as f64)) as f32 * area.size.height;
        let mut texts = Vec::new();

        let lines = (0..=steps).map(|ix| base - height(ix as f64 * step));
        for (ix, y) in lines.clone().enumerate() {
            // The size of the step gives the unit to the whole scale.
            let value = ix as f64 * step;
            let (value, unit, tick) = if step < 0.5 {
                (value * 1e3, "mW", step * 1e3)
            } else {
                (value, "W", step)
            };
            let text = format!("{} {unit}", format::number(value, usize::from(tick < 1.)));
            let origin = point(left - 8., y - TEXT * 0.7);
            texts.push(
                Text::new(text, origin, muted)
                    .font_size(px(TEXT))
                    .align(TextAlign::Right),
            );
        }
        let plot = Bounds {
            origin: bounds.origin + point(px(left), px(0.)),
            size: size(px(area.size.width), bounds.size.height),
        };
        Grid::new()
            .y(lines.skip(1).map(px))
            .stroke(grid)
            .paint(&plot, window);

        let quad_at = |x: f32, y: f32, width: f32, height: f32| Bounds {
            origin: bounds.origin + point(px(x), px(y)),
            size: size(px(width), px(height)),
        };
        window.paint_quad(fill(
            quad_at(left, base, area.size.width, 1.),
            cx.theme().border,
        ));

        let span = self.window.count() as i64 * self.window.step;
        let every = label_step(span, area.size.width);
        // shortcut: one offset for the whole period, ask the time zone slice by slice if the hours
        // before a clock change must be right.
        let shift = i64::from(self.offset.seconds());
        let first = (self.window.start + shift).div_euclid(every) * every - shift;
        for time in (0..)
            .map(|ix| first + ix * every)
            .take_while(|time| *time <= self.window.end)
        {
            let x = left + (time - self.window.start) as f32 / span as f32 * area.size.width;
            if x < left || x > left + area.size.width {
                continue;
            }
            window.paint_quad(fill(quad_at(x, base, 1., 4.), cx.theme().border));
            // Near the edges the label would leave the chart.
            if (left + 14. ..=left + area.size.width - 14.).contains(&x) {
                let midnight = (time + shift).rem_euclid(86_400) == 0;
                let text = if midnight {
                    format::day(time, self.offset)
                } else {
                    format::clock(time, self.offset, false)
                };
                let origin = point(x, base + 6.);
                texts.push(
                    Text::new(text, origin, muted)
                        .font_size(px(TEXT))
                        .align(TextAlign::Center),
                );
            }
        }
        PlotLabel::new(texts).paint(&bounds, window, cx);

        let band = self.band(area);
        let width = if band > 5. { band - GAP } else { band * 0.7 };
        let radius = px((width / 2.).min(4.));
        for (ix, column) in self.columns.iter().enumerate() {
            let Some(column) = column else { continue };
            let x = left + ix as f32 * band + (band - width) / 2.;
            let top = column.iter().rposition(|watts| height(*watts) >= 0.5);
            let mut y = base;
            for (level, watts) in column.iter().enumerate() {
                let tall = height(*watts) * self.appeared;
                if tall < 0.5 {
                    y -= tall;
                    continue;
                }
                // The gap from the series below is taken from this one, so the total stays right.
                let gap = if y < base && tall > GAP * 2. { GAP } else { 0. };
                let color = self.series[level].color;
                let mut quad = fill(quad_at(x, y - tall, width, tall - gap), color);
                if top == Some(level) {
                    let radius = radius.min(px(tall - gap));
                    quad = quad.corner_radii(Corners {
                        top_left: radius,
                        top_right: radius,
                        ..Default::default()
                    });
                }
                window.paint_quad(quad);
                y -= tall;
            }
        }
    }

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn accessibility_label(&self) -> Option<SharedString> {
        Some(self.label.clone())
    }

    fn appear(&mut self, appear: PlotAppear, _: &mut Window, _: &mut App) {
        self.appeared = appear.progress();
    }

    fn appear_generation(&self) -> Option<u64> {
        Some(self.generation)
    }

    fn tooltip_state(
        &self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        _: &App,
    ) -> Option<TooltipState> {
        let area = Self::area(bounds.size);
        let band = self.band(area);
        let along = position.x.as_f32() - area.origin.x;
        if along < 0. || position.y.as_f32() > area.origin.y + area.size.height {
            return None;
        }
        let ix = (along / band) as usize;
        self.columns.get(ix)?.as_ref()?;
        let center = area.origin.x + (ix as f32 + 0.5) * band;
        Some(TooltipState::new(ix, point(px(center), position.y), vec![]))
    }

    fn hover(&mut self, hover: Option<&PlotHover>, window: &mut Window, cx: &mut App) {
        self.hovered = hover.map(|hover| {
            hover
                .glide("band", hover.state().cross_line.x, window, cx)
                .as_f32()
        });
    }

    fn tooltip(
        &self,
        state: &TooltipState,
        cursor: Point<Pixels>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<AnyElement> {
        let column = self.columns.get(state.index)?.as_ref()?;
        let area = Self::area(bounds.size);
        let center = point(
            self.hovered.map_or(state.cross_line.x, px),
            state.cross_line.y,
        );
        let mut tooltip = Tooltip::new(cursor, bounds.size)
            .glide(false)
            .gap(px(8.))
            .title(self.span(state.index))
            .cross_line(
                CrossLine::new(center)
                    .span(area.origin.y, area.size.height)
                    .band(px(self.band(area))),
            );
        // In the order they are seen: from the top down.
        for (series, watts) in self.series.iter().zip(column).rev() {
            tooltip = tooltip.row(series.color, series.name.clone(), format::watts(*watts));
        }
        if self.series.len() > 1 {
            tooltip = tooltip.plain_row(t!("Total"), format::watts(column.iter().sum()));
        }
        Some(tooltip.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{label_step, nice_scale};

    #[test]
    fn axes_use_round_steps() {
        assert_eq!(nice_scale(6.2), (2., 4));
        assert_eq!(nice_scale(20.), (5., 4));
        assert_eq!(nice_scale(25.1), (10., 3));
        assert_eq!(nice_scale(0.), (1e-4, 1));
        assert_eq!(nice_scale(2e-4), (1e-4, 2));
        for max in [0.0123, 0.9, 1., 7.7, 48., 133.] {
            let (step, steps) = nice_scale(max);
            assert!(
                step * steps as f64 >= max * 0.9999 && (1..=4).contains(&steps),
                "{max}"
            );
        }
        assert_eq!(label_step(300, 1_100.), 60);
        assert_eq!(label_step(86_400, 1_100.), 7_200);
        assert_eq!(label_step(7 * 86_400, 280.), 172_800);
    }
}
