//! SII gateways and tokens. Every request is faked: nothing reaches SII.

#[path = "../common/mod.rs"]
mod common;

mod reclamo;
mod rest;
mod soap;
mod support;
mod token;
mod upload;
