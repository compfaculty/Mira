use super::Problem;
use crate::{ListQuery, PageInput, SearchInput};
use std::collections::BTreeMap;
use std::fmt::Write;

pub const ADMIN_MAX_FORM_BYTES: usize = 64 * 1024;
pub const ADMIN_MAX_QUERY_BYTES: usize = 64 * 1024;
pub const ADMIN_MAX_FORM_FIELDS: usize = 256;

pub(super) fn form(
    content_type: Option<&str>,
    body: &[u8],
) -> Result<Vec<(String, String)>, Problem> {
    if body.len() > ADMIN_MAX_FORM_BYTES {
        return Err(Problem(413, "The submitted form is too large."));
    }
    if !content_type.is_some_and(is_urlencoded) {
        return Err(Problem(415, "Submit a URL-encoded form."));
    }
    pairs(body, ADMIN_MAX_FORM_FIELDS).ok_or(Problem(400, "The submitted form is malformed."))
}

fn is_urlencoded(content_type: &str) -> bool {
    let mut parts = content_type.split(';');
    parts.next().is_some_and(|value| {
        value
            .trim()
            .eq_ignore_ascii_case("application/x-www-form-urlencoded")
    }) && parts.next().is_none_or(|parameter| {
        parameter.trim().eq_ignore_ascii_case("charset=utf-8") && parts.next().is_none()
    })
}

fn pairs(bytes: &[u8], max_fields: usize) -> Option<Vec<(String, String)>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut pairs = Vec::new();
    for pair in bytes.split(|&byte| byte == b'&') {
        if pairs.len() == max_fields {
            return None;
        }
        let equals = pair.iter().position(|&byte| byte == b'=')?;
        let name = decode(&pair[..equals])?;
        if name.is_empty() {
            return None;
        }
        pairs.push((name, decode(&pair[equals + 1..])?));
    }
    Some(pairs)
}

fn decode(mut source: &[u8]) -> Option<String> {
    let mut bytes = Vec::with_capacity(source.len());
    while let Some((&byte, rest)) = source.split_first() {
        source = rest;
        let decoded = match byte {
            b'+' => b' ',
            b'%' => {
                let [high, low, rest @ ..] = source else {
                    return None;
                };
                source = rest;
                (hex(*high)? << 4) | hex(*low)?
            }
            _ => byte,
        };
        bytes.push(decoded);
    }
    String::from_utf8(bytes).ok()
}

fn hex(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

pub(super) fn encode(output: &mut String, value: &str) {
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            output.push(char::from(byte));
        } else {
            let _ = write!(output, "%{byte:02X}");
        }
    }
}

pub(super) struct ListParams(BTreeMap<String, String>);

impl ListParams {
    pub(super) fn parse(query: &str) -> Result<Self, Problem> {
        let malformed = Problem(400, "The list query is malformed.");
        if query.len() > ADMIN_MAX_QUERY_BYTES {
            return Err(Problem(414, "The list query is too long."));
        }
        let mut params = BTreeMap::new();
        for (name, value) in pairs(query.as_bytes(), 8).ok_or(malformed)? {
            if !matches!(
                name.as_str(),
                "page"
                    | "page_size"
                    | "q"
                    | "search_field"
                    | "filter_field"
                    | "filter_value"
                    | "sort"
                    | "dir"
            ) || params.insert(name, value).is_some()
            {
                return Err(malformed);
            }
        }
        Ok(Self(params))
    }

    pub(super) fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    pub(super) fn query(&self) -> Result<ListQuery<'_>, Problem> {
        let malformed = Problem(
            400,
            "Choose a field and supply a value for each list option.",
        );
        let search_field = self.get("search_field").filter(|field| !field.is_empty());
        let search = match self.get("q") {
            Some(text) if !text.is_empty() => Some(SearchInput {
                field: search_field,
                text,
            }),
            _ if search_field.is_none() => None,
            _ => return Err(malformed),
        };
        let filter = match (self.get("filter_field"), self.get("filter_value")) {
            (None | Some(""), None | Some("")) => None,
            (Some(field), Some(value)) if !field.is_empty() => Some((field, value)),
            _ => return Err(malformed),
        };
        let sort = match (self.get("sort"), self.get("dir")) {
            (None, None) => None,
            (Some(field), Some(direction)) => Some((field, direction)),
            _ => return Err(malformed),
        };
        let page = self.get("page").map(|page| {
            page.strip_prefix("cursor:")
                .map_or(PageInput::Number(page), PageInput::Cursor)
        });
        Ok(ListQuery {
            page,
            page_size: self.get("page_size"),
            search,
            filter,
            sort,
        })
    }

    /// The service has already accepted these parameters. Drop any previous
    /// page when changing sort or advancing pagination.
    pub(super) fn url(&self, mut base: String, replacements: &[(&str, &str)]) -> String {
        let mut separator = '?';
        let current = self
            .0
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .filter(|(key, _)| *key != "page" && !replacements.iter().any(|(name, _)| name == key));
        for (name, value) in current.chain(replacements.iter().copied()) {
            base.push(separator);
            encode(&mut base, name);
            base.push('=');
            encode(&mut base, value);
            separator = '&';
        }
        base
    }
}
