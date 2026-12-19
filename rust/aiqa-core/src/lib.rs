//! aiqa: an autonomous QA platform for AI applications, ported from the Python package `aiqa`.
#![allow(clippy::too_many_arguments)]

pub mod access;
pub mod agent;
pub mod audit;
pub mod auth;
pub mod calibrate;
pub mod checks;
pub mod cli;
pub mod cli_spec;
pub mod compare;
pub mod config;
pub mod cost;
pub mod dataset;
pub mod difflib;
pub mod error;
pub mod evidence;
pub mod frameworks;
pub mod gates;
pub mod http;
pub mod jsonschema;
pub mod judge;
pub mod labeling;
pub mod llm;
pub mod owasp;
pub mod port;
pub mod portfolio;
pub mod py;
pub mod pyre;
pub mod quickstart;
pub mod report;
pub mod runner;
pub mod server;
pub mod summary;
pub mod targets;
pub mod tickets;
pub mod yaml;

/// `aiqa.__version__`.
pub const VERSION: &str = "0.2.0";
