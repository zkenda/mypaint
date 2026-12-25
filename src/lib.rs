//! MyPaint: open it and paint.
//!
//! The painting engine (documents, layers, history, brushes, file formats, pen input) is
//! PhotoCraft's, used as a library. This crate is the painter's app around it:
//!
//! - [`app`]: what is open, what each action does, saving
//! - [`canvas`]: the pen on the canvas, tools and overlays
//! - [`stroke`], [`mix`], [`pigment`]: strokes, wet paint, color mixing
//! - [`perspective`]: vanishing points, the grid and the ruler that strokes follow
//! - [`display`], [`flat`], [`view`]: getting the painting on screen fast
//! - [`brushes`], [`brush_set`], [`tips`]: the brush library
//! - [`storage`], [`replay`], [`export`], [`paper`]: pages on disk and what leaves them
//! - [`tablet`], [`keymap`], [`settings`]: the user's hand and habits
//! - [`glass`]: the window see-through, over another program
//! - [`ui`], [`pad`]: the interface and the mixing palette

pub mod app;
pub mod brush_set;
pub mod brushes;
pub mod canvas;
pub mod display;
pub mod engine;
pub mod export;
pub mod flat;
pub mod glass;
pub mod keymap;
pub mod mix;
pub mod pad;
pub mod paper;
pub mod perspective;
pub mod pigment;
pub mod replay;
pub mod settings;
pub mod storage;
pub mod stroke;
pub mod tablet;
pub mod tips;
pub mod ui;
pub mod view;
