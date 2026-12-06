// SPDX-License-Identifier: Apache-2.0
//! # dataworks-ui
//!
//! The DataWorks design system and custom widgets, built on iced:
//!
//! * [`brand`]: the logo.
//! * [`theme`]: semantic color tokens (dark-first) with WCAG-checked contrast.
//! * [`fonts`] and [`icon`]: embedded Inter, JetBrains Mono and Lucide.
//! * [`titlebar`]: idiomatic custom window chrome per OS.
//! * [`grid`]: a virtualized, GPU-drawn data grid for tables of any size.
//! * [`code`]: the code editor, drawing only what is on screen.
//! * [`chart`]: small, fast charts for the column inspector.
//! * [`motion`]: short eased transitions, as pure functions of time.
//! * [`splitter`]: draggable gaps that resize islands.
//! * [`menu`]: right-click menus.
//! * [`appear`]: overlays scaling and settling into place.
//! * [`hover`]: hover highlights that fade.
#![forbid(unsafe_code)]

pub mod appear;
pub mod brand;
pub mod chart;
pub mod code;
pub mod cursor;
pub mod filetype;
pub mod fonts;
pub mod grid;
pub mod hover;
pub mod icon;
pub mod menu;
pub mod motion;
pub mod rest;
pub mod smooth;
pub mod splitter;
pub mod style;
pub mod theme;
pub mod titlebar;

pub use icon::Icon;
pub use theme::{Appearance, Syntax, Tokens, contrast};
