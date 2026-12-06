use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;

/// Keys are 1 to 64 ASCII bytes and start with a lowercase letter. Model
/// slugs then allow lowercase letters, digits, and hyphens. Field names
/// allow lowercase letters, digits, and underscores.
#[derive(Debug, Clone, Copy)]
pub struct ModelDescriptor {
    pub slug: &'static str,
    /// Nonblank display text of at most 128 Unicode scalar values, with no controls.
    pub label: &'static str,
    pub fields: &'static [FieldDescriptor],
    pub capabilities: FieldCapabilities,
    pub actions: Actions,
    pub pagination: Pagination,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDescriptor {
    pub name: &'static str,
    pub kind: FieldKind,
    pub presence: Presence,
    pub exposure: Exposure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Length bounds count Unicode scalar values.
    String {
        length: Bounds<usize>,
    },
    Integer {
        range: Bounds<i64>,
    },
    Boolean,
    Timestamp,
    Choice(&'static [&'static str]),
    Relation(Relation),
}

/// Inclusive optional bounds. A string minimum of 1 expresses non-empty.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bounds<T> {
    pub min: Option<T>,
    pub max: Option<T>,
}

impl<T: Ord> Bounds<T> {
    fn is_inverted(&self) -> bool {
        matches!((&self.min, &self.max), (Some(min), Some(max)) if min > max)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Required,
    Optional,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Exposure {
    /// Eligible only for capabilities that explicitly name the field.
    Eligible,
    #[default]
    Excluded,
    Sensitive,
}

impl Exposure {
    pub(crate) fn is_hidden(self) -> bool {
        self != Self::Eligible
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relation {
    /// Admin model slug. Resolve it through the registry before offering a
    /// lookup. The target can be registered later or omitted.
    pub target_model: &'static str,
    pub max_lookup_results: NonZeroU32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FieldCapabilities {
    pub list: &'static [&'static str],
    pub detail: &'static [&'static str],
    pub search: &'static [&'static str],
    pub filter: &'static [&'static str],
    pub sort: &'static [&'static str],
    pub editable: &'static [&'static str],
    /// Can mark hidden fields for documentation. Hidden fields are never
    /// returned by the registry, including in the read-only capability.
    pub read_only: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldCapability {
    List,
    Detail,
    Search,
    Filter,
    Sort,
    Editable,
    ReadOnly,
}

impl FieldCapability {
    const ALL: [Self; 7] = [
        Self::List,
        Self::Detail,
        Self::Search,
        Self::Filter,
        Self::Sort,
        Self::Editable,
        Self::ReadOnly,
    ];
}

impl FieldCapabilities {
    pub(crate) fn names(self, capability: FieldCapability) -> &'static [&'static str] {
        match capability {
            FieldCapability::List => self.list,
            FieldCapability::Detail => self.detail,
            FieldCapability::Search => self.search,
            FieldCapability::Filter => self.filter,
            FieldCapability::Sort => self.sort,
            FieldCapability::Editable => self.editable,
            FieldCapability::ReadOnly => self.read_only,
        }
    }
}

/// Opt-in mutation capabilities. Each mutation also requires authorization.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Actions {
    pub create: bool,
    pub update: bool,
    pub delete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pagination {
    pub default_page_size: u32,
    pub max_page_size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationError {
    InvalidModelSlug,
    InvalidModelLabel,
    DuplicateModel(&'static str),
    InvalidFieldName,
    DuplicateField(&'static str),
    UnknownField(FieldCapability, &'static str),
    HiddenField(FieldCapability, &'static str),
    EditableAndReadOnly(&'static str),
    InvalidPagination,
    InvalidValidatorBounds(&'static str),
    InvalidChoices(&'static str),
    InvalidRelationTarget(&'static str),
}

impl fmt::Display for RegistrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModelSlug => formatter.write_str("invalid admin model slug"),
            Self::InvalidModelLabel => formatter.write_str("invalid admin model label"),
            Self::DuplicateModel(slug) => write!(formatter, "duplicate admin model {slug}"),
            Self::InvalidFieldName => formatter.write_str("invalid admin field name"),
            Self::DuplicateField(name) => write!(formatter, "duplicate admin field {name}"),
            Self::UnknownField(capability, name) => {
                write!(formatter, "undeclared admin field {name} in {capability:?}")
            }
            Self::HiddenField(capability, name) => {
                write!(formatter, "hidden admin field {name} in {capability:?}")
            }
            Self::EditableAndReadOnly(name) => {
                write!(
                    formatter,
                    "admin field {name} is both editable and read-only"
                )
            }
            Self::InvalidPagination => formatter.write_str("invalid admin pagination bounds"),
            Self::InvalidValidatorBounds(name) => {
                write!(formatter, "invalid validator bounds for admin field {name}")
            }
            Self::InvalidChoices(name) => {
                write!(formatter, "invalid choices for admin field {name}")
            }
            Self::InvalidRelationTarget(name) => {
                write!(formatter, "invalid relation target for admin field {name}")
            }
        }
    }
}

impl std::error::Error for RegistrationError {}

impl ModelDescriptor {
    pub(crate) fn validate(
        &self,
    ) -> Result<BTreeMap<&'static str, &'static FieldDescriptor>, RegistrationError> {
        if !valid_identifier(self.slug, b'-') {
            return Err(RegistrationError::InvalidModelSlug);
        }
        if self.label.trim().is_empty()
            || self.label.chars().take(129).count() > 128
            || self.label.chars().any(char::is_control)
        {
            return Err(RegistrationError::InvalidModelLabel);
        }
        if self.pagination.default_page_size == 0
            || self.pagination.default_page_size > self.pagination.max_page_size
        {
            return Err(RegistrationError::InvalidPagination);
        }

        let mut fields = BTreeMap::new();
        for field in self.fields {
            field.validate()?;
            if fields.insert(field.name, field).is_some() {
                return Err(RegistrationError::DuplicateField(field.name));
            }
        }

        for capability in FieldCapability::ALL {
            for &name in self.capabilities.names(capability) {
                let field = fields
                    .get(name)
                    .ok_or(RegistrationError::UnknownField(capability, name))?;
                if field.exposure.is_hidden() && capability != FieldCapability::ReadOnly {
                    return Err(RegistrationError::HiddenField(capability, name));
                }
            }
        }
        for &name in self.capabilities.editable {
            if self.capabilities.read_only.contains(&name) {
                return Err(RegistrationError::EditableAndReadOnly(name));
            }
        }

        Ok(fields)
    }
}

impl FieldDescriptor {
    fn validate(&self) -> Result<(), RegistrationError> {
        if !valid_identifier(self.name, b'_') {
            return Err(RegistrationError::InvalidFieldName);
        }

        match self.kind {
            FieldKind::String { length } if length.is_inverted() => {
                Err(RegistrationError::InvalidValidatorBounds(self.name))
            }
            FieldKind::Integer { range } if range.is_inverted() => {
                Err(RegistrationError::InvalidValidatorBounds(self.name))
            }
            FieldKind::Choice(values)
                if values.is_empty()
                    || values.iter().enumerate().any(|(index, value)| {
                        value.trim().is_empty() || values[..index].contains(value)
                    }) =>
            {
                Err(RegistrationError::InvalidChoices(self.name))
            }
            FieldKind::Relation(relation) if !valid_identifier(relation.target_model, b'-') => {
                Err(RegistrationError::InvalidRelationTarget(self.name))
            }
            _ => Ok(()),
        }
    }
}

pub(crate) fn valid_identifier(value: &str, separator: u8) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes().split_first().is_some_and(|(first, rest)| {
            first.is_ascii_lowercase()
                && rest.iter().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == separator
                })
        })
}

#[cfg(test)]
mod tests {
    use super::Exposure;

    #[test]
    fn default_exposure_is_excluded() {
        assert_eq!(Exposure::default(), Exposure::Excluded);
    }
}
