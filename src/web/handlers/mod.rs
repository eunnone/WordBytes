//! HTTP handlers of the web layer.

pub mod analyze;
pub mod csv;
pub mod ext;
pub mod grammar;
pub mod help;
pub mod lab;
pub mod lemmatize;
pub mod library;
pub mod library_import;
pub mod page_edit;
pub mod player;
pub mod reader;
pub mod reader_panel;
pub mod settings;
pub mod stats;
pub mod study;
pub mod vocabulary;
pub mod vocabulary_frequency;

pub(crate) use crate::services::panel::article_for_gender;
