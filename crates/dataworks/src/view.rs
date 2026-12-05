// SPDX-License-Identifier: Apache-2.0
//! Rendering: turns [`App`] state into widgets.

use dataworks_data::{ColumnKind, ColumnProfile, Dataset, Stats, format_float};
use dataworks_platform::Platform;
use dataworks_ui::chart::Histogram;
use dataworks_ui::grid::DataGrid;
use dataworks_ui::titlebar::TitleBar;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{
    Space, button, column, container, mouse_area, row, scrollable, stack, text, text_input,
};
use iced::window::Direction;
use iced::{Alignment, Element, Length, Padding, mouse};

use crate::app::{App, Message, Tab, TabContent, Table};
use crate::explorer::Node;

/// Width of the activity rail.
const RAIL: f32 = 46.0;
/// Width of the explorer sidebar.
const SIDEBAR: f32 = 248.0;
/// Width of the column inspector.
const INSPECTOR: f32 = 292.0;

type El<'a> = Element<'a, Message>;

/// The root view.
pub(crate) fn view(app: &App) -> El<'_> {
    let t = app.tokens;
    let mut body = row![rail(app)];
    if app.sidebar {
        body = body.push(sidebar(app));
    }
    let body = body.push(vline(t)).push(main_area(app));
    let content = column![
        title_bar(app),
        hline(t),
        body.height(Length::Fill),
        hline(t),
        status_bar(app)
    ];
    let root: El<'_> = container(content).style(style::surface(t.bg_base)).into();
    if app.chrome.native_buttons || app.maximized {
        root
    } else {
        stack![root, resize_edges()].into()
    }
}

fn hline<'a>(t: Tokens) -> El<'a> {
    container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(style::divider(t))
        .into()
}

fn vline<'a>(t: Tokens) -> El<'a> {
    container(Space::new())
        .width(1)
        .height(Length::Fill)
        .style(style::divider(t))
        .into()
}

fn label<'a>(
    s: impl text::IntoFragment<'a>,
    size: f32,
    color: iced::Color,
) -> iced::widget::Text<'a> {
    text(s).size(size).color(color).font(fonts::UI)
}

// ---------------------------------------------------------------- title bar

fn title_bar(app: &App) -> El<'_> {
    let t = app.tokens;
    let brand = row![
        Icon::Layers.view(16.0).color(t.accent),
        text("DataWorks")
            .font(fonts::UI_SEMIBOLD)
            .size(13.0)
            .color(t.text),
        label("/", 13.0, t.text_faint),
        label(app.explorer.name(), 13.0, t.text_dim),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([0, 8]);

    let search = container(
        text_input("Search files…", &app.search)
            .on_input(Message::Search)
            .font(fonts::UI)
            .size(12.5)
            .padding([5, 10])
            .icon(text_input::Icon {
                font: fonts::ICONS,
                code_point: Icon::Search.codepoint(),
                size: Some(12.0.into()),
                spacing: 8.0,
                side: text_input::Side::Left,
            })
            .style(style::search_field(t)),
    )
    .width(420);

    let appearance_icon = match app.appearance() {
        dataworks_ui::Appearance::Dark => Icon::Sun,
        dataworks_ui::Appearance::Light => Icon::Moon,
    };
    let trailing = row![
        icon_button(t, Icon::PanelLeft, app.sidebar, Message::ToggleSidebar),
        icon_button(t, appearance_icon, false, Message::ToggleAppearance),
        Space::new().width(6),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    TitleBar::new(&app.chrome, t)
        .maximized(app.maximized)
        .leading(brand)
        .center(search)
        .trailing(trailing)
        .view(Message::TitleBar)
}

fn icon_button<'a>(t: Tokens, icon: Icon, active: bool, msg: Message) -> El<'a> {
    button(container(icon.view(15.0)).center(Length::Fill))
        .width(30)
        .height(28)
        .padding(0)
        .style(style::ghost(t, active))
        .on_press(msg)
        .into()
}

// ---------------------------------------------------------------- sidebar

fn rail(app: &App) -> El<'_> {
    let t = app.tokens;
    let item = |icon: Icon, active: bool| -> El<'_> {
        container(
            icon.view(18.0)
                .color(if active { t.text } else { t.text_faint }),
        )
        .center_x(RAIL)
        .height(40)
        .center_y(40)
        .into()
    };
    let top = column![
        item(Icon::FileText, true),
        item(Icon::Search, false),
        item(Icon::Database, false),
        item(Icon::Package, false),
    ];
    container(
        column![
            top,
            Space::new().height(Length::Fill),
            item(Icon::Settings, false)
        ]
        .padding([6, 0]),
    )
    .width(RAIL)
    .height(Length::Fill)
    .style(style::panel(t))
    .into()
}

fn sidebar(app: &App) -> El<'_> {
    let t = app.tokens;
    let header = row![
        label("EXPLORER", 11.0, t.text_faint).font(fonts::UI_SEMIBOLD),
        Space::new().width(Length::Fill),
        pixi_badge(app),
    ]
    .align_y(Alignment::Center)
    .padding([10, 14]);

    let active = app.active_tab().map(|tab| tab.path.as_path());
    let filtering = !app.search.trim().is_empty();
    let rows = app
        .explorer
        .visible(&app.search)
        .into_iter()
        .map(|n| tree_row(app, n, active, filtering));
    let tree = scrollable(column(rows).padding([0, 6]).spacing(1)).height(Length::Fill);
    container(column![header, tree])
        .width(SIDEBAR)
        .height(Length::Fill)
        .style(style::panel(t))
        .into()
}

fn pixi_badge(app: &App) -> El<'_> {
    let t = app.tokens;
    let (color, msg) = if app.explorer.has_pixi {
        (t.success, "pixi")
    } else {
        (t.text_faint, "no pixi")
    };
    container(
        row![
            Icon::Box.view(10.0),
            text(msg).size(10.5).font(fonts::UI_MEDIUM)
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([2, 6])
    .style(style::badge(color))
    .into()
}

fn tree_row<'a>(app: &'a App, n: &'a Node, active: Option<&std::path::Path>, flat: bool) -> El<'a> {
    let t = app.tokens;
    let depth = if flat { 0 } else { n.depth };
    #[allow(clippy::cast_precision_loss, reason = "depth is at most 6")]
    let indent = 6.0 + depth as f32 * 14.0;
    let is_active = active == Some(n.path.as_path());
    let (chevron, icon, icon_color) = if n.is_dir {
        let open = app.explorer.is_expanded(&n.path);
        (
            Some(if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            }),
            if open { Icon::FolderOpen } else { Icon::Folder },
            t.text_dim,
        )
    } else {
        let color = match n.format {
            Some(f) if f.is_random_access() => t.accent,
            Some(_) => t.kind_color(ColumnKind::Float),
            None => t.text_faint,
        };
        (None, Icon::for_file(n.format), color)
    };
    let chevron: El<'_> = chevron.map_or_else(
        || Space::new().width(12).into(),
        |c| c.view(12.0).color(t.text_faint).width(12).into(),
    );
    let content = row![
        Space::new().width(indent),
        chevron,
        icon.view(14.0).color(icon_color),
        label(&n.name, 12.5, if is_active { t.text } else { t.text_dim }),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let msg = if n.is_dir {
        Message::ToggleFolder(n.path.clone())
    } else {
        Message::Open(n.path.clone())
    };
    button(content)
        .width(Length::Fill)
        .height(26)
        .padding([0, 4])
        .style(style::ghost(t, is_active))
        .on_press(msg)
        .into()
}

// ---------------------------------------------------------------- main area

fn main_area(app: &App) -> El<'_> {
    let t = app.tokens;
    let Some(tab) = app.active_tab() else {
        return welcome(app);
    };
    let body: El<'_> = match &tab.content {
        TabContent::Loading => centered(
            t,
            Icon::Sparkles,
            "Loading…",
            tab.path.display().to_string(),
        ),
        TabContent::Failed(e) => centered(t, Icon::CircleAlert, "Could not open file", e.clone()),
        TabContent::Text(s) => text_preview(t, s),
        TabContent::Table(table) => table_view(app, table),
    };
    column![tab_strip(app), hline(t), body]
        .width(Length::Fill)
        .into()
}

fn tab_strip(app: &App) -> El<'_> {
    let t = app.tokens;
    let tabs = app.tabs.iter().map(|tab| tab_button(app, tab));
    container(row(tabs).height(36))
        .width(Length::Fill)
        .style(style::panel(t))
        .into()
}

fn tab_button<'a>(app: &'a App, tab: &'a Tab) -> El<'a> {
    let t = app.tokens;
    let active = app.active == Some(tab.id);
    let format = dataworks_data::Format::from_path(&tab.path);
    let close = button(Icon::Close.view(11.0))
        .padding(3)
        .style(style::ghost(t, false))
        .on_press(Message::CloseTab(tab.id));
    let accent: El<'_> = container(Space::new())
        .width(Length::Fill)
        .height(2)
        .style(style::surface(if active { t.accent } else { t.bg_panel }))
        .into();
    let inner = row![
        Icon::for_file(format)
            .view(13.0)
            .color(if active { t.accent } else { t.text_faint }),
        label(&tab.title, 12.5, if active { t.text } else { t.text_dim }).font(fonts::UI_MEDIUM),
        close,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([0, 12]);
    // Fixed width: Fill children (the accent line) would otherwise stretch the tab.
    #[allow(clippy::cast_precision_loss, reason = "title lengths are small")]
    let width = tab.title.chars().count() as f32 * 7.3 + 82.0;
    button(column![accent, container(inner).center_y(Length::Fill)])
        .width(width)
        .height(36)
        .padding(0)
        .style(style::tab(t, active))
        .on_press(Message::SelectTab(tab.id))
        .into()
}

fn table_view<'a>(app: &'a App, table: &'a Table) -> El<'a> {
    let t = app.tokens;
    let grid = DataGrid::new(
        table.dataset.columns(),
        &table.widths,
        table.dataset.row_count(),
        &table.page,
        t,
    )
    .view(table.view)
    .selected(table.selected)
    .on_scroll(Message::Scrolled)
    .on_select(Message::SelectColumn)
    .into_element();
    let main = column![toolbar(t, &table.dataset), hline(t), grid];
    row![main.width(Length::Fill), vline(t), inspector(t, table)].into()
}

fn toolbar(t: Tokens, ds: &Dataset) -> El<'_> {
    let format = ds
        .format()
        .map_or_else(|| "frame".to_owned(), |f| f.to_string());
    let mode = if ds.is_lazy() {
        "streamed from disk"
    } else {
        "in memory"
    };
    row![
        text(ds.name())
            .font(fonts::UI_SEMIBOLD)
            .size(14.0)
            .color(t.text),
        pill(t, format, t.accent),
        label(
            format!(
                "{} rows × {} columns",
                thousands(ds.row_count()),
                ds.columns().len()
            ),
            12.5,
            t.text_dim
        ),
        Space::new().width(Length::Fill),
        row![
            Icon::Cpu.view(12.0).color(t.text_faint),
            label(format!("Polars · {mode}"), 12.0, t.text_faint)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .padding([10, 16])
    .into()
}

fn pill<'a>(t: Tokens, s: String, color: iced::Color) -> El<'a> {
    let _ = t;
    container(text(s).size(11.0).font(fonts::UI_SEMIBOLD))
        .padding([2, 8])
        .style(style::badge(color))
        .into()
}

// ---------------------------------------------------------------- inspector

fn inspector<'a>(t: Tokens, table: &'a Table) -> El<'a> {
    let body: El<'a> = match (
        table.selected.and_then(|i| table.dataset.columns().get(i)),
        &table.profile,
    ) {
        (None, _) => column![
            Icon::ChartColumn.view(22.0).color(t.text_faint),
            label("Select a column", 13.0, t.text_dim).font(fonts::UI_MEDIUM),
            label(
                "Click any header to profile its values.",
                12.0,
                t.text_faint
            ),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .padding([40, 20])
        .width(Length::Fill)
        .into(),
        (Some(c), None) => column![
            section_title(t, c.kind, &c.name, &c.dtype),
            label("Profiling…", 12.0, t.text_faint)
        ]
        .spacing(14)
        .into(),
        (Some(c), Some(p)) => profile_view(t, p, &c.dtype),
    };
    container(scrollable(container(body).padding(16)))
        .width(INSPECTOR)
        .height(Length::Fill)
        .style(style::panel(t))
        .into()
}

fn section_title<'a>(t: Tokens, kind: ColumnKind, name: &'a str, dtype: &'a str) -> El<'a> {
    column![
        label("COLUMN", 10.5, t.text_faint).font(fonts::UI_SEMIBOLD),
        row![
            Icon::for_kind(kind).view(15.0).color(t.kind_color(kind)),
            text(name).font(fonts::UI_SEMIBOLD).size(16.0).color(t.text),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        container(text(dtype).font(fonts::MONO).size(11.0))
            .padding([2, 7])
            .style(style::badge(t.kind_color(kind))),
    ]
    .spacing(6)
    .into()
}

fn profile_view<'a>(t: Tokens, p: &'a ColumnProfile, dtype: &'a str) -> El<'a> {
    let completeness = 1.0 - p.null_fraction();
    let mut col = column![
        section_title(t, p.kind, &p.name, dtype),
        stat_cards(t, p),
        meter(t, "Completeness", completeness, t.success),
    ]
    .spacing(18);
    match &p.stats {
        Stats::Numeric {
            min,
            max,
            mean,
            std,
            median,
            histogram,
        } => {
            col = col.push(
                column![
                    label("DISTRIBUTION", 10.5, t.text_faint).font(fonts::UI_SEMIBOLD),
                    Histogram::new(histogram.counts.clone(), t.kind_color(p.kind), t.border)
                        .into_element(84.0),
                    row![
                        label(format_float(*min), 11.0, t.text_faint).font(fonts::MONO),
                        Space::new().width(Length::Fill),
                        label(format_float(*max), 11.0, t.text_faint).font(fonts::MONO),
                    ],
                ]
                .spacing(8),
            );
            col = col.push(kv_list(
                t,
                vec![
                    ("Mean", format_float(*mean)),
                    ("Median", format_float(*median)),
                    ("Std dev", format_float(*std)),
                    ("Min", format_float(*min)),
                    ("Max", format_float(*max)),
                ],
            ));
        }
        Stats::Categorical { top } => {
            let total = p.count.max(1);
            let bars = top.iter().map(|(v, n)| {
                #[allow(clippy::cast_precision_loss, reason = "a ratio for display")]
                let frac = *n as f32 / total as f32;
                top_value(t, v, *n, frac, t.kind_color(p.kind))
            });
            col = col.push(
                column![label("MOST FREQUENT", 10.5, t.text_faint).font(fonts::UI_SEMIBOLD)]
                    .extend(bars)
                    .spacing(10),
            );
        }
        Stats::None => {}
    }
    col.into()
}

fn stat_cards<'a>(t: Tokens, p: &ColumnProfile) -> El<'a> {
    let card = |name: &'static str, value: String| -> El<'a> {
        container(
            column![
                label(name, 10.5, t.text_faint).font(fonts::UI_MEDIUM),
                text(value).font(fonts::MONO).size(12.5).color(t.text)
            ]
            .spacing(4),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(style::card(t))
        .into()
    };
    row![
        card("Rows", thousands(p.count)),
        card("Nulls", thousands(p.nulls)),
        card(
            "Distinct",
            p.distinct.map_or_else(|| "—".to_owned(), thousands)
        ),
    ]
    .spacing(8)
    .into()
}

fn meter<'a>(t: Tokens, name: &'static str, fraction: f64, color: iced::Color) -> El<'a> {
    #[allow(clippy::cast_possible_truncation, reason = "a ratio for display")]
    let f = fraction.clamp(0.0, 1.0) as f32;
    column![
        row![
            label(name, 12.0, t.text_dim),
            Space::new().width(Length::Fill),
            label(format!("{:.1}%", f * 100.0), 12.0, t.text).font(fonts::MONO),
        ],
        bar(t, f, color),
    ]
    .spacing(6)
    .into()
}

fn bar<'a>(t: Tokens, f: f32, color: iced::Color) -> El<'a> {
    let filled = (f * 1000.0).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=1000"
    )]
    let (a, b) = (filled as u16, (1000.0 - filled) as u16);
    container(row![
        container(Space::new())
            .width(Length::FillPortion(a.max(1)))
            .height(6)
            .style(move |_: &iced::Theme| {
                container::Style {
                    background: Some(color.into()),
                    border: iced::Border {
                        radius: 3.0.into(),
                        ..iced::Border::default()
                    },
                    ..container::Style::default()
                }
            }),
        Space::new().width(Length::FillPortion(b)),
    ])
    .style(move |_: &iced::Theme| container::Style {
        background: Some(t.bg_hover.into()),
        border: iced::Border {
            radius: 3.0.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

fn top_value(t: Tokens, v: &str, n: u64, frac: f32, color: iced::Color) -> El<'_> {
    column![
        row![
            label(v, 12.0, t.text).font(fonts::MONO),
            Space::new().width(Length::Fill),
            label(thousands(n), 11.5, t.text_dim).font(fonts::MONO),
        ],
        bar(t, frac, color),
    ]
    .spacing(5)
    .into()
}

fn kv_list<'a>(t: Tokens, items: Vec<(&'static str, String)>) -> El<'a> {
    column(items.into_iter().map(|(k, v)| {
        row![
            label(k, 12.0, t.text_dim),
            Space::new().width(Length::Fill),
            label(v, 12.0, t.text).font(fonts::MONO)
        ]
        .into()
    }))
    .spacing(8)
    .into()
}

// ---------------------------------------------------------------- misc views

fn text_preview(t: Tokens, s: &str) -> El<'_> {
    let lines = s.lines().enumerate().map(|(i, l)| {
        row![
            container(label((i + 1).to_string(), 12.0, t.text_faint).font(fonts::MONO))
                .width(44)
                .align_right(44),
            label(l, 12.5, t.text).font(fonts::MONO),
        ]
        .spacing(16)
        .into()
    });
    let banner = row![
        Icon::Code.view(12.0).color(t.text_faint),
        label(
            "Read-only preview · the DataWorks editor lands in milestone 2",
            11.5,
            t.text_faint
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .padding([8, 16]);
    column![
        banner,
        hline(t),
        scrollable(column(lines).spacing(3).padding(Padding::from([12, 8]))).height(Length::Fill)
    ]
    .into()
}

fn centered<'a>(t: Tokens, icon: Icon, title: &'static str, detail: String) -> El<'a> {
    container(
        column![
            icon.view(28.0).color(t.text_faint),
            text(title)
                .font(fonts::UI_SEMIBOLD)
                .size(15.0)
                .color(t.text),
            label(detail, 12.5, t.text_dim),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn welcome(app: &App) -> El<'_> {
    let t = app.tokens;
    container(
        column![
            Icon::Layers.view(42.0).color(t.accent),
            text("DataWorks")
                .font(fonts::UI_SEMIBOLD)
                .size(26.0)
                .color(t.text),
            label(
                "Open a CSV, Parquet, Arrow, JSON or Excel file from the explorer.",
                13.5,
                t.text_dim
            ),
        ]
        .spacing(12)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn status_bar(app: &App) -> El<'_> {
    let t = app.tokens;
    let item = |icon: Icon, s: String| -> El<'_> {
        row![
            icon.view(11.0).color(t.text_faint),
            label(s, 11.5, t.text_dim)
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    };
    let mut left = row![item(Icon::GitBranch, "main".to_owned())]
        .spacing(16)
        .align_y(Alignment::Center);
    left = left.push(item(
        Icon::Box,
        if app.explorer.has_pixi {
            "pixi workspace".to_owned()
        } else {
            "no pixi workspace".to_owned()
        },
    ));
    if let Some(n) = &app.notice {
        left = left.push(
            row![
                Icon::CircleAlert.view(11.0).color(t.danger),
                label(n, 11.5, t.danger)
            ]
            .spacing(5),
        );
    }
    let mut right = row![].spacing(16).align_y(Alignment::Center);
    if let Some(TabContent::Table(table)) = app.active_tab().map(|tab| &tab.content) {
        let ds = &table.dataset;
        if ds.byte_size() > 0 {
            right = right.push(item(Icon::Database, human_bytes(ds.byte_size())));
        }
        right = right.push(item(
            Icon::Play,
            format!("opened in {} ms", table.open_time.as_millis()),
        ));
        right = right.push(item(
            Icon::Table,
            format!("{} × {}", thousands(ds.row_count()), ds.columns().len()),
        ));
    }
    right = right.push(item(Icon::Layers, chrome_label(app.chrome.os)));
    container(
        row![left, Space::new().width(Length::Fill), right]
            .align_y(Alignment::Center)
            .padding([0, 12]),
    )
    .height(26)
    .center_y(26)
    .width(Length::Fill)
    .style(style::panel(t))
    .into()
}

fn chrome_label(os: Platform) -> String {
    match os {
        Platform::MacOs => "macOS chrome",
        Platform::Windows => "Windows chrome",
        Platform::Linux => "Linux chrome",
    }
    .to_owned()
}

/// Invisible resize handles along the window edges (undecorated windows).
fn resize_edges<'a>() -> El<'a> {
    use mouse::Interaction as I;
    const B: f32 = 5.0;
    let edge = |d: Direction, w: Length, h: Length, cursor: I| -> El<'a> {
        mouse_area(Space::new().width(w).height(h))
            .on_press(Message::ResizeFrom(d))
            .interaction(cursor)
            .into()
    };
    let fixed = Length::Fixed(B);
    column![
        row![
            edge(
                Direction::NorthWest,
                fixed,
                fixed,
                I::ResizingDiagonallyDown
            ),
            edge(Direction::North, Length::Fill, fixed, I::ResizingVertically),
            edge(Direction::NorthEast, fixed, fixed, I::ResizingDiagonallyUp),
        ],
        row![
            edge(
                Direction::West,
                fixed,
                Length::Fill,
                I::ResizingHorizontally
            ),
            Space::new().width(Length::Fill).height(Length::Fill),
            edge(
                Direction::East,
                fixed,
                Length::Fill,
                I::ResizingHorizontally
            ),
        ]
        .height(Length::Fill),
        row![
            edge(Direction::SouthWest, fixed, fixed, I::ResizingDiagonallyUp),
            edge(Direction::South, Length::Fill, fixed, I::ResizingVertically),
            edge(
                Direction::SouthEast,
                fixed,
                fixed,
                I::ResizingDiagonallyDown
            ),
        ],
    ]
    .into()
}

/// Formats an integer with thin thousands separators.
pub(crate) fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats a byte count with binary units.
pub(crate) fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    #[allow(clippy::cast_precision_loss, reason = "display only")]
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formatting() {
        assert_eq!(thousands(0), "0", "zero");
        assert_eq!(thousands(999), "999", "no separator");
        assert_eq!(thousands(1_000), "1,000", "one separator");
        assert_eq!(thousands(12_345_678), "12,345,678", "many");
        assert_eq!(human_bytes(512), "512 B", "bytes");
        assert_eq!(human_bytes(1536), "1.5 KiB", "kib");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB", "gib");
        assert_eq!(chrome_label(Platform::MacOs), "macOS chrome", "label");
        assert_eq!(chrome_label(Platform::Windows), "Windows chrome", "label");
        assert_eq!(chrome_label(Platform::Linux), "Linux chrome", "label");
    }

    /// Renders the whole window headlessly in every major state.
    #[test]
    fn renders_every_state() {
        use crate::app::tests::{app, open_now, workspace};
        use crate::args::Args;
        use dataworks_ui::Appearance;
        use iced_test::simulator::Simulator;

        let d = workspace();
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let render = |a: &App| {
            let mut ui =
                Simulator::with_size(settings.clone(), iced::Size::new(1280.0, 800.0), view(a));
            let _ok = ui.snapshot(&a.tokens.iced_theme()).unwrap();
        };
        for platform in Platform::ALL {
            for appearance in [Appearance::Dark, Appearance::Light] {
                let mut a = app(Args {
                    workspace: Some(d.path().into()),
                    chrome: Some(platform),
                    appearance,
                    select_column: Some(0),
                    ..Args::default()
                });
                render(&a); // welcome screen
                let _task = a.update(Message::Search("csv".into()));
                render(&a); // filtered explorer
                let id = open_now(&mut a, d.path().join("t.csv"));
                render(&a); // table, profiling in progress
                for col in [0, 1] {
                    let p = match &a.active_tab().unwrap().content {
                        TabContent::Table(t) => t.dataset.profile(col).unwrap(),
                        _ => unreachable!("table expected"),
                    };
                    let _task = a.update(Message::SelectColumn(col));
                    let _task = a.update(Message::Profiled(id, col, Ok(p)));
                    render(&a); // numeric and categorical inspector
                }
                a.notice = Some("something happened".into());
                open_now(&mut a, d.path().join("notes.md"));
                render(&a); // text preview
                open_now(&mut a, d.path().join("missing.csv"));
                render(&a); // failure
                let _task = a.update(Message::Open(d.path().join("loading.csv")));
                render(&a); // loading
                let _task = a.update(Message::ToggleSidebar);
                let _task = a.update(Message::TitleBar(
                    dataworks_ui::titlebar::Action::ToggleMaximize,
                ));
                render(&a); // maximized, no sidebar
            }
        }
    }
}
