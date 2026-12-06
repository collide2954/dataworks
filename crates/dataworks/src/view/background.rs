// SPDX-License-Identifier: Apache-2.0
//! The background work in the status bar, as JetBrains IDEs show it: what
//! is running, and a thin bar that fills as it goes or, when how far along
//! it is cannot be known, sweeps to show it is still going.

use std::f32::consts::TAU;
use std::time::Duration;

use dataworks_ui::{Tokens, style};
use iced::widget::{Space, column, container, row, tooltip};
use iced::{Alignment, Border, Color, Theme};

use super::{El, TIP_DELAY, TextSize, label};
use crate::app::App;

/// The bar's size.
const WIDTH: f32 = 96.0;
const HEIGHT: f32 = 4.0;
/// The sweeping part of a bar that cannot say how far along it is.
const SWEEP: f32 = 30.0;
/// One sweep there and back.
const PERIOD: Duration = Duration::from_millis(1600);

/// What is running, or nothing when all is quiet.
pub(super) fn background(app: &App) -> Option<El<'_>> {
    let jobs = app.background();
    let first = jobs.first()?;
    let t = app.tokens;
    let mut content = row![label(first.title.clone(), TextSize::Small, t.text_dim)]
        .spacing(8)
        .align_y(Alignment::Center);
    if jobs.len() > 1 {
        content = content.push(label(
            format!("+{}", jobs.len() - 1),
            TextSize::Small,
            t.text_faint,
        ));
    }
    let since = app.motions.busy_since.unwrap_or(app.now);
    let sweep = app
        .motion
        .then(|| sweep(app.now.saturating_duration_since(since)));
    content = content.push(bar(t, first.progress, sweep));
    // Hovering lists everything that runs.
    let list = column(
        jobs.iter()
            .map(|job| label(job.title.clone(), TextSize::Body, t.text).into()),
    )
    .spacing(4);
    Some(
        tooltip(
            content,
            container(list).padding([5, 9]).style(style::card(t)),
            tooltip::Position::Top,
        )
        .gap(6)
        .delay(TIP_DELAY)
        .into(),
    )
}

/// How far through its sweep an endless bar is `elapsed` after the work
/// began, `0..=1`, easing in and out at each end.
pub(super) fn sweep(elapsed: Duration) -> f32 {
    let turn = (elapsed.as_secs_f32() / PERIOD.as_secs_f32()).fract();
    (1.0 - (turn * TAU).cos()) / 2.0
}

/// A thin bar: filled `progress` of the way, or with a part sweeping
/// across at `sweep` when progress is unknown (still, at the start, with
/// motion reduced).
fn bar<'a>(t: Tokens, progress: Option<f32>, sweep: Option<f32>) -> El<'a> {
    let (offset, width) = match progress {
        Some(p) => (0.0, WIDTH * p.clamp(0.0, 1.0)),
        None => ((WIDTH - SWEEP) * sweep.unwrap_or(0.0), SWEEP),
    };
    let fill = container(Space::new().width(width).height(HEIGHT))
        .style(move |_: &Theme| rounded(t.accent));
    container(row![Space::new().width(offset), fill])
        .width(WIDTH)
        .height(HEIGHT)
        .clip(true)
        .style(move |_: &Theme| rounded(t.bg_hover))
        .into()
}

fn rounded(color: Color) -> container::Style {
    container::Style {
        background: Some(color.into()),
        border: Border {
            radius: (HEIGHT / 2.0).into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweeps_there_and_back() {
        assert!(sweep(Duration::ZERO) < 1e-6, "starts at the left");
        let half = sweep(PERIOD / 2);
        assert!((half - 1.0).abs() < 1e-3, "the right halfway: {half}");
        let quarter = sweep(PERIOD / 4);
        assert!((quarter - 0.5).abs() < 1e-3, "the middle: {quarter}");
        assert!(sweep(PERIOD) < 1e-3, "back again");
    }
}
