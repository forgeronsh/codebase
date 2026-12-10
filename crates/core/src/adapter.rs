//! Adapters: how an intention reaches a provider, declared as data.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug)]
pub struct Adapter {
    name: String,
    provider: String,
    executable: String,
    intentions: BTreeMap<String, Intention>,
}

#[derive(Debug)]
pub struct Intention {
    output: OutputFormat,
    capabilities: BTreeSet<Capability>,
    check: Option<Vec<String>>,
    fix: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capability {
    Check,
    Fix,
    Files,
    Position,
    Rule,
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Json,
    Sarif,
    Lines,
}

#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    #[error("{0}")]
    Syntax(String),
}

#[derive(Debug, thiserror::Error)]
pub enum RequestError {
    #[error("")]
    IntentionNotServed { adapter: String },
}

impl Adapter {
    pub fn parse(_source: &str) -> Result<Self, AdapterError> {
        Err(AdapterError::Syntax(String::new()))
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn provider(&self) -> &str {
        &self.provider
    }
    pub fn executable(&self) -> &str {
        &self.executable
    }
    pub fn intentions(&self) -> impl Iterator<Item = &str> {
        self.intentions.keys().map(String::as_str)
    }
    pub fn intention(&self, name: &str) -> Option<&Intention> {
        self.intentions.get(name)
    }
    pub fn require(
        &self,
        _intention: &str,
        _needed: &[Capability],
    ) -> Result<&Intention, RequestError> {
        Err(RequestError::IntentionNotServed {
            adapter: self.name.clone(),
        })
    }
}

impl Intention {
    pub fn output(&self) -> OutputFormat {
        self.output
    }
    pub fn declares(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
    pub fn check_args(&self) -> Option<&[String]> {
        self.check.as_deref()
    }
    pub fn fix_args(&self) -> Option<&[String]> {
        self.fix.as_deref()
    }
}

#[cfg(test)]
mod tests;
