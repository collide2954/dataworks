// SPDX-License-Identifier: Apache-2.0
//! # dataworks-lang
//!
//! The languages DataWorks reads: forgiving lexers for [`sql`], [`python`]
//! and [`r`], and [`highlight_line`], which tags one line of code for its
//! colors. Every lexer scans a line at a time and hands the next line a
//! small state (an open string or comment), so an editor can highlight
//! the lines on screen without reading the whole file again.
#![forbid(unsafe_code)]

mod highlight;
pub mod python;
pub mod r;
pub mod sql;

pub use highlight::{Language, LineState, Span, Tag, highlight_line};
