//! aiqa: an autonomous QA platform for AI applications, ported from the Python package `aiqa`.
#![allow(clippy::too_many_arguments)]

pub mod auth;
pub mod checks;
pub mod config;
pub mod cost;
pub mod dataset;
pub mod error;
pub mod http;
pub mod jsonschema;
pub mod judge;
pub mod llm;
pub mod py;
pub mod pyre;
pub mod targets;
pub mod yaml;
pub mod frameworks;
pub mod gates;
pub mod owasp;
pub mod report;
pub mod runner;
pub mod compare;
pub mod difflib;
pub mod access;
pub mod audit;
pub mod calibrate;
pub mod labeling;
pub mod portfolio;
pub mod server;
pub mod summary;
pub mod evidence;
pub mod tickets;
pub mod agent;
pub mod quickstart;
