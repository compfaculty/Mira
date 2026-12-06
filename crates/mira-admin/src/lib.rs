//! Opt-in model metadata and server-side administration contracts.
//!
//! An application registers static descriptors at startup. Request code resolves
//! names through the registry and a field capability. Use [AdminService] to
//! enforce policy, validate query and mutation input, and stage mutation audit.

#![forbid(unsafe_code)]

mod descriptor;
mod html;
mod input;
mod service;

pub use descriptor::*;
pub use html::*;
pub use input::*;
pub use service::*;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Contains only explicitly registered, validated models.
#[derive(Default)]
pub struct AdminRegistry {
    models: BTreeMap<&'static str, RegisteredModel>,
}

impl AdminRegistry {
    /// Validates the entire descriptor before making it visible in the registry.
    pub fn register(&mut self, descriptor: ModelDescriptor) -> Result<(), RegistrationError> {
        if self.models.contains_key(descriptor.slug) {
            return Err(RegistrationError::DuplicateModel(descriptor.slug));
        }
        let fields = descriptor.validate()?;
        self.models
            .insert(descriptor.slug, RegisteredModel { descriptor, fields });
        Ok(())
    }

    pub fn model(&self, slug: &str) -> Result<&RegisteredModel, LookupError> {
        self.models.get(slug).ok_or(LookupError::ModelUnavailable)
    }

    pub fn models(&self) -> impl Iterator<Item = &RegisteredModel> {
        self.models.values()
    }
}

/// Validated metadata. Raw declarations are kept private so capability lookups
/// can only return fields exposed for the requested operation.
pub struct RegisteredModel {
    descriptor: ModelDescriptor,
    fields: BTreeMap<&'static str, &'static FieldDescriptor>,
}

impl RegisteredModel {
    pub fn slug(&self) -> &'static str {
        self.descriptor.slug
    }

    pub fn label(&self) -> &'static str {
        self.descriptor.label
    }

    pub fn actions(&self) -> Actions {
        self.descriptor.actions
    }

    pub fn pagination(&self) -> Pagination {
        self.descriptor.pagination
    }

    /// Resolves an exact, allowlisted name for a single capability. The returned
    /// name comes from the declaration and can be mapped to a backend identifier.
    pub fn resolve_field(
        &self,
        capability: FieldCapability,
        name: &str,
    ) -> Result<&'static FieldDescriptor, LookupError> {
        if !self
            .descriptor
            .capabilities
            .names(capability)
            .contains(&name)
        {
            return Err(LookupError::FieldUnavailable(capability));
        }
        self.exposed_field(name)
            .ok_or(LookupError::FieldUnavailable(capability))
    }

    /// Lists exposed fields in declaration order for the selected capability.
    pub fn fields(
        &self,
        capability: FieldCapability,
    ) -> impl Iterator<Item = &'static FieldDescriptor> + Clone {
        let mut seen = BTreeSet::new();
        self.descriptor
            .capabilities
            .names(capability)
            .iter()
            .filter_map(move |&name| {
                seen.insert(name)
                    .then(|| self.exposed_field(name))
                    .flatten()
            })
    }

    fn exposed_field(&self, name: &str) -> Option<&'static FieldDescriptor> {
        self.fields
            .get(name)
            .copied()
            .filter(|field| !field.exposure.is_hidden())
    }
}

/// Request-facing errors omit the input and use the same denial for an unknown,
/// hidden, or disallowed field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupError {
    ModelUnavailable,
    FieldUnavailable(FieldCapability),
}

impl fmt::Display for LookupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelUnavailable => formatter.write_str("admin model is unavailable"),
            Self::FieldUnavailable(capability) => {
                write!(formatter, "admin field is unavailable for {capability:?}")
            }
        }
    }
}

impl std::error::Error for LookupError {}
