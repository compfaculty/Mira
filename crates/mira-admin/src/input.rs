use crate::{Bounds, FieldCapability, FieldKind, LookupError, Presence, RegisteredModel};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const MAX_SEARCH_LENGTH: usize = 256;
const DEFAULT_MAX_STRING_LENGTH: usize = 4096;
const MAX_PAGE_SIZE: u32 = 1000;
const MAX_OFFSET: u64 = 100_000;
const MAX_CURSOR_LENGTH: usize = 256;
const MAX_RECORD_ID_LENGTH: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueError {
    Length,
    ControlCharacter,
    Integer,
    Range,
    Boolean,
    Timestamp,
    Choice,
    RecordId,
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Length => "text length is outside the allowed bounds",
            Self::ControlCharacter => "control characters are forbidden",
            Self::Integer => "enter a signed 64-bit decimal integer",
            Self::Range => "integer is outside the allowed range",
            Self::Boolean => "enter true or false",
            Self::Timestamp => "enter a valid UTC timestamp ending in Z",
            Self::Choice => "select an allowed option",
            Self::RecordId => "enter a valid record identifier",
        })
    }
}

impl std::error::Error for ValueError {}

/// An opaque, case-sensitive ID. Its first byte is ASCII alphanumeric.
/// Subsequent bytes can also be underscores or hyphens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordId<'a>(&'a str);

impl<'a> RecordId<'a> {
    pub fn parse(value: &'a str) -> Result<Self, ValueError> {
        if value.len() > MAX_RECORD_ID_LENGTH
            || !value.as_bytes().split_first().is_some_and(|(first, rest)| {
                first.is_ascii_alphanumeric() && rest.iter().all(|&byte| is_token_byte(byte))
            })
        {
            return Err(ValueError::RecordId);
        }
        Ok(Self(value))
    }

    pub fn as_str(self) -> &'a str {
        self.0
    }
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

/// Values are data for parameter binding. Field identifiers come from registry metadata.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldValue<'a> {
    String(&'a str),
    Integer(i64),
    Boolean(bool),
    Timestamp(&'a str),
    Choice(&'static str),
    Relation {
        target_model: &'static str,
        id: RecordId<'a>,
    },
}

pub(crate) fn validate_value(kind: FieldKind, value: &str) -> Result<FieldValue<'_>, ValueError> {
    match kind {
        FieldKind::String { length } => {
            let max = length
                .max
                .unwrap_or_else(|| DEFAULT_MAX_STRING_LENGTH.max(length.min.unwrap_or(0)));
            validate_text(value, length.min.unwrap_or(0), max)?;
            Ok(FieldValue::String(value))
        }
        FieldKind::Integer {
            range: Bounds { min, max },
        } => {
            // Reject oversized input before parsing. A sign and 19 digits fit in 20 bytes.
            if value.len() > 20 {
                return Err(ValueError::Integer);
            }
            let parsed = value.parse::<i64>().map_err(|_| ValueError::Integer)?;
            if min.is_some_and(|min| parsed < min) || max.is_some_and(|max| parsed > max) {
                return Err(ValueError::Range);
            }
            Ok(FieldValue::Integer(parsed))
        }
        FieldKind::Boolean => match value {
            "true" => Ok(FieldValue::Boolean(true)),
            "false" => Ok(FieldValue::Boolean(false)),
            _ => Err(ValueError::Boolean),
        },
        FieldKind::Timestamp if valid_timestamp(value) => Ok(FieldValue::Timestamp(value)),
        FieldKind::Timestamp => Err(ValueError::Timestamp),
        FieldKind::Choice(options) => options
            .iter()
            .copied()
            .find(|option| *option == value)
            .map(FieldValue::Choice)
            .ok_or(ValueError::Choice),
        FieldKind::Relation(relation) => Ok(FieldValue::Relation {
            target_model: relation.target_model,
            id: RecordId::parse(value)?,
        }),
    }
}

fn validate_text(value: &str, min: usize, max: usize) -> Result<(), ValueError> {
    let mut length = 0;
    for character in value.chars() {
        if length == max {
            return Err(ValueError::Length);
        }
        if character.is_control() {
            return Err(ValueError::ControlCharacter);
        }
        length += 1;
    }
    if length < min {
        return Err(ValueError::Length);
    }
    Ok(())
}

// UTC Gregorian timestamps use YYYY-MM-DDTHH:MM:SS[.fraction]Z. Fractional
// seconds allow 1 to 9 digits. Leap seconds and year zero are unsupported.
fn valid_timestamp(value: &str) -> bool {
    let Some((whole, fraction)) = value
        .as_bytes()
        .strip_suffix(b"Z")
        .and_then(|bytes| bytes.split_at_checked(19))
    else {
        return false;
    };
    if [whole[4], whole[7], whole[10], whole[13], whole[16]] != *b"--T::" {
        return false;
    }
    let Some(year) = decimal(&whole[..4]) else {
        return false;
    };
    let Some(month) = decimal(&whole[5..7]) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    let valid_fraction = match fraction {
        [] => true,
        [b'.', digits @ ..] => {
            (1..=9).contains(&digits.len()) && digits.iter().all(u8::is_ascii_digit)
        }
        _ => false,
    };
    year > 0
        && decimal(&whole[8..10]).is_some_and(|day| (1..=days).contains(&day))
        && decimal(&whole[11..13]).is_some_and(|hour| hour < 24)
        && decimal(&whole[14..16]).is_some_and(|minute| minute < 60)
        && decimal(&whole[17..19]).is_some_and(|second| second < 60)
        && valid_fraction
}

fn decimal(bytes: &[u8]) -> Option<u16> {
    bytes.iter().try_fold(0, |value, &byte| {
        byte.is_ascii_digit()
            .then(|| value * 10 + u16::from(byte - b'0'))
    })
}

#[derive(Clone, Copy, Default)]
pub struct ListQuery<'a> {
    pub page: Option<PageInput<'a>>,
    pub page_size: Option<&'a str>,
    pub search: Option<SearchInput<'a>>,
    pub filter: Option<(&'a str, &'a str)>,
    pub sort: Option<(&'a str, &'a str)>,
}

#[derive(Clone, Copy)]
pub enum PageInput<'a> {
    Number(&'a str),
    Cursor(&'a str),
}

#[derive(Clone, Copy)]
pub struct SearchInput<'a> {
    /// Omit the field to search all fields declared with the Search capability.
    pub field: Option<&'a str>,
    pub text: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page<'a> {
    Number { offset: u64 },
    Cursor(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

pub struct ValidatedSearch<'a> {
    pub fields: Vec<&'static str>,
    pub text: &'a str,
}

pub struct ValidatedListQuery<'a> {
    page: Page<'a>,
    page_size: u32,
    search: Option<ValidatedSearch<'a>>,
    filter: Option<(&'static str, FieldValue<'a>)>,
    sort: Option<(&'static str, SortDirection)>,
}

impl<'a> ValidatedListQuery<'a> {
    pub fn page(&self) -> Page<'a> {
        self.page
    }

    pub fn page_size(&self) -> u32 {
        self.page_size
    }

    pub fn search(&self) -> Option<&ValidatedSearch<'a>> {
        self.search.as_ref()
    }

    pub fn filter(&self) -> Option<(&'static str, FieldValue<'a>)> {
        self.filter
    }

    pub fn sort(&self) -> Option<(&'static str, SortDirection)> {
        self.sort
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    Lookup(LookupError),
    PageNumber,
    PageSize,
    Cursor,
    Search(ValueError),
    Filter {
        field: &'static str,
        error: ValueError,
    },
    SortDirection,
}

impl fmt::Display for QueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lookup(error) => error.fmt(formatter),
            Self::PageNumber => {
                formatter.write_str("page number or offset is outside the allowed bounds")
            }
            Self::PageSize => formatter.write_str("page size is outside the allowed bounds"),
            Self::Cursor => formatter.write_str("invalid page cursor"),
            Self::Search(error) => write!(formatter, "search: {error}"),
            Self::Filter { field, error } => write!(formatter, "filter {field}: {error}"),
            Self::SortDirection => formatter.write_str("sort direction must be asc or desc"),
        }
    }
}

impl std::error::Error for QueryError {}

impl From<LookupError> for QueryError {
    fn from(error: LookupError) -> Self {
        Self::Lookup(error)
    }
}

impl<'a> ListQuery<'a> {
    pub fn validate(self, model: &RegisteredModel) -> Result<ValidatedListQuery<'a>, QueryError> {
        let pagination = model.pagination();
        let max_size = pagination.max_page_size.min(MAX_PAGE_SIZE);
        let page_size = match self.page_size {
            Some(value) => positive_decimal(value)
                .filter(|&size| size <= max_size)
                .ok_or(QueryError::PageSize)?,
            None => pagination.default_page_size.min(max_size),
        };
        let page = match self.page {
            None => Page::Number { offset: 0 },
            Some(PageInput::Number(value)) => {
                let number = positive_decimal(value).ok_or(QueryError::PageNumber)?;
                let offset = u64::from(number - 1) * u64::from(page_size);
                if offset > MAX_OFFSET {
                    return Err(QueryError::PageNumber);
                }
                Page::Number { offset }
            }
            Some(PageInput::Cursor(cursor)) => {
                if !(1..=MAX_CURSOR_LENGTH).contains(&cursor.len())
                    || !cursor.bytes().all(is_token_byte)
                {
                    return Err(QueryError::Cursor);
                }
                Page::Cursor(cursor)
            }
        };
        let search = self
            .search
            .map(|search| validate_search(model, search))
            .transpose()?;
        let filter = self
            .filter
            .map(|(name, value)| {
                let field = model.resolve_field(FieldCapability::Filter, name)?;
                let value =
                    validate_value(field.kind, value).map_err(|error| QueryError::Filter {
                        field: field.name,
                        error,
                    })?;
                Ok::<_, QueryError>((field.name, value))
            })
            .transpose()?;
        let sort = self
            .sort
            .map(|(name, direction)| {
                let field = model.resolve_field(FieldCapability::Sort, name)?;
                let direction = match direction {
                    "asc" => SortDirection::Ascending,
                    "desc" => SortDirection::Descending,
                    _ => return Err(QueryError::SortDirection),
                };
                Ok((field.name, direction))
            })
            .transpose()?;
        Ok(ValidatedListQuery {
            page,
            page_size,
            search,
            filter,
            sort,
        })
    }
}

fn positive_decimal(value: &str) -> Option<u32> {
    if value.len() > 10 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&number| number > 0)
}

fn validate_search<'a>(
    model: &RegisteredModel,
    search: SearchInput<'a>,
) -> Result<ValidatedSearch<'a>, QueryError> {
    let capability = FieldCapability::Search;
    let fields = if let Some(name) = search.field {
        vec![model.resolve_field(capability, name)?.name]
    } else {
        model
            .fields(capability)
            .map(|field| {
                model
                    .resolve_field(capability, field.name)
                    .map(|field| field.name)
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    if fields.is_empty() {
        return Err(LookupError::FieldUnavailable(capability).into());
    }
    validate_text(search.text, 1, MAX_SEARCH_LENGTH).map_err(QueryError::Search)?;
    Ok(ValidatedSearch {
        fields,
        text: search.text,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationKind {
    Create,
    Update,
}

/// Pairs preserve duplicate keys from the transport parser.
pub struct MutationInput<'a>(pub &'a [(&'a str, &'a str)]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldIssue {
    Required,
    Duplicate,
    Invalid(ValueError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutationError {
    /// A generic error prevents disclosure of hidden or unregistered names.
    UnavailableField,
    EmptyUpdate,
    Fields(BTreeMap<&'static str, FieldIssue>),
}

impl fmt::Display for MutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnavailableField => {
                formatter.write_str("a submitted field is unavailable for editing")
            }
            Self::EmptyUpdate => formatter.write_str("submit at least one editable field"),
            Self::Fields(issues) => {
                let mut separator = "";
                for (field, issue) in issues {
                    write!(formatter, "{separator}{field}: ")?;
                    match issue {
                        FieldIssue::Required => formatter.write_str("a value is required")?,
                        FieldIssue::Duplicate => formatter.write_str("submit this field once")?,
                        FieldIssue::Invalid(error) => error.fmt(formatter)?,
                    }
                    separator = ", ";
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for MutationError {}

pub struct ValidatedChanges<'a> {
    fields: BTreeMap<&'static str, FieldValue<'a>>,
}

impl<'a> ValidatedChanges<'a> {
    pub fn fields(&self) -> impl Iterator<Item = (&'static str, FieldValue<'a>)> + '_ {
        self.fields.iter().map(|(&name, &value)| (name, value))
    }
}

impl<'a> MutationInput<'a> {
    pub fn validate(
        self,
        model: &RegisteredModel,
        kind: MutationKind,
    ) -> Result<ValidatedChanges<'a>, MutationError> {
        self.validate_pairs(model, kind, false)
    }

    pub(crate) fn validate_pairs(
        self,
        model: &RegisteredModel,
        kind: MutationKind,
        browser_form: bool,
    ) -> Result<ValidatedChanges<'a>, MutationError> {
        let capability = FieldCapability::Editable;
        let mut seen = BTreeSet::new();
        let mut fields = BTreeMap::new();
        let mut issues = BTreeMap::new();
        for &(name, raw) in self.0 {
            let field = model
                .resolve_field(capability, name)
                .map_err(|_| MutationError::UnavailableField)?;
            if !seen.insert(field.name) {
                issues.insert(field.name, FieldIssue::Duplicate);
                return Err(MutationError::Fields(issues));
            }
            match validate_value(field.kind, raw) {
                Ok(value) => {
                    fields.insert(field.name, value);
                }
                // Browser controls submit blank values. Treat a blank optional
                // control as absent when the field type has no blank value.
                Err(_)
                    if browser_form && raw.is_empty() && field.presence == Presence::Optional => {}
                Err(error) => {
                    issues.insert(field.name, FieldIssue::Invalid(error));
                }
            }
        }
        if kind == MutationKind::Create {
            for field in model.fields(capability) {
                if field.presence == Presence::Required && !seen.contains(field.name) {
                    issues.insert(field.name, FieldIssue::Required);
                }
            }
        }
        if !issues.is_empty() {
            return Err(MutationError::Fields(issues));
        }
        if kind == MutationKind::Update && fields.is_empty() {
            return Err(MutationError::EmptyUpdate);
        }
        Ok(ValidatedChanges { fields })
    }
}
