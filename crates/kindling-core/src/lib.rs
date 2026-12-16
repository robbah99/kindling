#![allow(clippy::chunks_exact_to_as_chunks, clippy::type_complexity)]
//! Core library for Kindling, an unofficial editor for the Atomic AmpliFire: file formats,
//! USB protocol, parameter map, IR conversion, backup and restore.

pub mod backup;
pub mod blocks;
pub mod datafile;
pub mod editor;
pub mod ir;
pub mod params;
pub mod preset;
pub mod protocol;
