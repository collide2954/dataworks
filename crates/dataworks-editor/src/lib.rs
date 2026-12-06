// SPDX-License-Identifier: Apache-2.0
//! # dataworks-editor
//!
//! The model behind DataWorks' code editor, with no UI in it:
//!
//! * [`Editor`]: text in a rope (100 MB files edit as fast as small
//!   ones), any number of selections, undo grouped the way people type,
//!   folding, and syntax highlighting with the line lexers of
//!   `dataworks-lang`.
//! * [`Action`]: everything that changes an editor. The view turns input
//!   into actions; the editor applies them.
//! * [`View`]: the scroll position and size the view reports, so motions
//!   like Page Down and scrolling to the caret work without the UI.
//!
//! Positions are character offsets into the text; columns on screen are
//! display columns, where a tab reaches the next stop of four and a wide
//! character takes two.
#![forbid(unsafe_code)]

mod cells;
mod editor;
mod fold;
mod guides;
mod history;
mod lines;
mod motion;
mod multi;
mod pairs;
#[cfg(test)]
mod props;
mod selection;
mod syntax;
pub mod text;
mod view;

pub use cells::{cell_at, cell_markers, cell_title};
pub use editor::{Action, Click, Editor, Motion};
pub use fold::{Folds, foldable, region_at};
pub use guides::{Guides, guides};
pub use history::Run;
pub use selection::{Selection, Selections};
pub use syntax::{Language, MAX_BYTES, Span, Tag};
pub use view::View;
