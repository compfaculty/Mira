use mira_admin::{
    Actions, AdminRegistry, Bounds, Exposure, FieldCapabilities, FieldCapability, FieldDescriptor,
    FieldKind, LookupError, ModelDescriptor, Pagination, Presence, RegistrationError, Relation,
};
use std::num::NonZeroU32;

const NAME: FieldDescriptor = FieldDescriptor {
    name: "name",
    kind: FieldKind::String {
        length: Bounds {
            min: Some(1),
            max: Some(80),
        },
    },
    presence: Presence::Required,
    exposure: Exposure::Eligible,
};

const ITEM: ModelDescriptor = ModelDescriptor {
    slug: "catalog-items",
    label: "Catalog items",
    fields: &[
        NAME,
        FieldDescriptor {
            name: "state",
            kind: FieldKind::Choice(&["draft", "ready"]),
            presence: Presence::Required,
            exposure: Exposure::Eligible,
        },
        FieldDescriptor {
            name: "owner",
            kind: FieldKind::Relation(Relation {
                target_model: "accounts",
                max_lookup_results: NonZeroU32::new(12).unwrap(),
            }),
            presence: Presence::Optional,
            exposure: Exposure::Eligible,
        },
    ],
    capabilities: FieldCapabilities {
        list: &["state", "name"],
        detail: &["name", "state", "owner"],
        search: &["name"],
        filter: &["state"],
        sort: &["name"],
        editable: &["name", "owner"],
        read_only: &["state"],
    },
    actions: Actions {
        create: true,
        update: true,
        delete: false,
    },
    pagination: Pagination {
        default_page_size: 20,
        max_page_size: 50,
    },
};

const ACCOUNT: ModelDescriptor = ModelDescriptor {
    slug: "accounts",
    label: "Accounts",
    fields: &[
        NAME,
        FieldDescriptor {
            name: "password_hash",
            exposure: Exposure::Sensitive,
            ..NAME
        },
        FieldDescriptor {
            name: "internal_note",
            exposure: Exposure::Excluded,
            ..NAME
        },
        FieldDescriptor {
            name: "unlisted",
            ..NAME
        },
    ],
    capabilities: FieldCapabilities {
        list: &["name"],
        detail: &["name"],
        search: &[],
        filter: &[],
        sort: &[],
        editable: &[],
        read_only: &["name", "password_hash", "internal_note"],
    },
    actions: Actions {
        create: false,
        update: false,
        delete: false,
    },
    ..ITEM
};

const CAPABILITIES: [FieldCapability; 7] = [
    FieldCapability::List,
    FieldCapability::Detail,
    FieldCapability::Search,
    FieldCapability::Filter,
    FieldCapability::Sort,
    FieldCapability::Editable,
    FieldCapability::ReadOnly,
];

#[test]
fn only_explicitly_registered_models_and_exposed_fields_are_available() {
    let mut registry = AdminRegistry::default();
    registry.register(ITEM).unwrap();
    let item = registry.model(ITEM.slug).unwrap();
    let owner = item
        .resolve_field(FieldCapability::Detail, "owner")
        .unwrap();
    assert_eq!(owner.presence, Presence::Optional);
    let FieldKind::Relation(relation) = owner.kind else {
        panic!("expected relation metadata");
    };
    assert_eq!(relation.max_lookup_results.get(), 12);
    assert_eq!(
        registry.model(relation.target_model).err(),
        Some(LookupError::ModelUnavailable)
    );

    registry.register(ACCOUNT).unwrap();
    assert_eq!(
        registry
            .models()
            .map(|model| model.slug())
            .collect::<Vec<_>>(),
        ["accounts", "catalog-items"]
    );
    let account = registry.model(relation.target_model).unwrap();
    assert_eq!(account.label(), "Accounts");
    assert_eq!(account.actions(), Actions::default());
    for capability in CAPABILITIES {
        for name in ["password_hash", "internal_note", "unlisted"] {
            assert_eq!(
                account.resolve_field(capability, name),
                Err(LookupError::FieldUnavailable(capability))
            );
            assert!(account.fields(capability).all(|field| field.name != name));
        }
    }

    let item = registry.model(ITEM.slug).unwrap();
    assert!(item.actions().create);
    assert_eq!(item.pagination().max_page_size, 50);
    assert_eq!(
        item.fields(FieldCapability::List)
            .map(|field| field.name)
            .collect::<Vec<_>>(),
        ["state", "name"]
    );
    assert_eq!(
        registry.model("password_hash").err(),
        Some(LookupError::ModelUnavailable)
    );
}

#[test]
fn duplicate_model_slug_keeps_original_registration() {
    let mut registry = AdminRegistry::default();
    registry.register(ITEM).unwrap();
    let duplicate = ModelDescriptor {
        label: "Other",
        ..ITEM
    };
    assert_eq!(
        registry.register(duplicate),
        Err(RegistrationError::DuplicateModel(ITEM.slug))
    );
    assert_eq!(registry.model(ITEM.slug).unwrap().label(), ITEM.label);
    assert_eq!(registry.models().count(), 1);
}

#[test]
fn rejects_duplicate_field_names() {
    assert_rejected(
        ModelDescriptor {
            fields: &[NAME, NAME],
            ..ITEM
        },
        RegistrationError::DuplicateField("name"),
    );
}

#[test]
fn all_capabilities_reject_undeclared_fields() {
    for capability in CAPABILITIES {
        assert_rejected(
            ModelDescriptor {
                capabilities: only(capability, &["missing"]),
                ..ITEM
            },
            RegistrationError::UnknownField(capability, "missing"),
        );
    }
}

#[test]
fn exposed_capabilities_reject_sensitive_and_excluded_fields() {
    for capability in CAPABILITIES
        .into_iter()
        .filter(|capability| *capability != FieldCapability::ReadOnly)
    {
        for names in [&["password_hash"][..], &["internal_note"][..]] {
            assert_rejected(
                ModelDescriptor {
                    capabilities: only(capability, names),
                    ..ACCOUNT
                },
                RegistrationError::HiddenField(capability, names[0]),
            );
        }
    }
}

#[test]
fn rejects_editable_and_read_only_conflict() {
    assert_rejected(
        ModelDescriptor {
            capabilities: FieldCapabilities {
                read_only: &["name"],
                ..ITEM.capabilities
            },
            ..ITEM
        },
        RegistrationError::EditableAndReadOnly("name"),
    );
}

#[test]
fn rejects_invalid_pagination() {
    for (default, max) in [(0, 0), (0, 10), (1, 0), (11, 10)] {
        assert_rejected(
            ModelDescriptor {
                pagination: Pagination {
                    default_page_size: default,
                    max_page_size: max,
                },
                ..ITEM
            },
            RegistrationError::InvalidPagination,
        );
    }
}

#[test]
fn validates_identifier_characters_and_byte_limits() {
    const MAX: &str = "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijkl";
    const TOO_LONG: &str = "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklm";
    for invalid in [
        "",
        "9items",
        "Items",
        "item/name",
        "item_name",
        "itèms",
        TOO_LONG,
    ] {
        assert_rejected(
            ModelDescriptor {
                slug: invalid,
                ..ITEM
            },
            RegistrationError::InvalidModelSlug,
        );
    }

    const INVALID_FIELDS: &[FieldDescriptor] = &[
        FieldDescriptor { name: "", ..NAME },
        FieldDescriptor {
            name: "9name",
            ..NAME
        },
        FieldDescriptor {
            name: "Name",
            ..NAME
        },
        FieldDescriptor {
            name: "field-name",
            ..NAME
        },
        FieldDescriptor {
            name: "name.suffix",
            ..NAME
        },
        FieldDescriptor {
            name: "nàme",
            ..NAME
        },
        FieldDescriptor {
            name: TOO_LONG,
            ..NAME
        },
    ];
    for index in 0..INVALID_FIELDS.len() {
        assert_rejected(
            ModelDescriptor {
                fields: &INVALID_FIELDS[index..=index],
                ..ITEM
            },
            RegistrationError::InvalidFieldName,
        );
    }
    let mut registry = AdminRegistry::default();
    registry
        .register(ModelDescriptor {
            slug: MAX,
            fields: &[FieldDescriptor { name: MAX, ..NAME }],
            capabilities: only(FieldCapability::Detail, &[MAX]),
            ..ITEM
        })
        .unwrap();
    assert_eq!(
        registry
            .model(MAX)
            .unwrap()
            .resolve_field(FieldCapability::Detail, MAX)
            .unwrap()
            .name,
        MAX
    );
}

#[test]
fn rejects_invalid_labels() {
    const TOO_LONG: &str = concat!(
        "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijkl",
        "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijkl",
        "a",
    );
    for label in ["", "   ", "Catalog\nitems", TOO_LONG] {
        assert_rejected(
            ModelDescriptor { label, ..ITEM },
            RegistrationError::InvalidModelLabel,
        );
    }
}

#[test]
fn rejects_invalid_validator_bounds() {
    const INVALID_FIELDS: &[FieldDescriptor] = &[
        FieldDescriptor {
            kind: FieldKind::String {
                length: Bounds {
                    min: Some(9),
                    max: Some(8),
                },
            },
            ..NAME
        },
        FieldDescriptor {
            kind: FieldKind::Integer {
                range: Bounds {
                    min: Some(-1),
                    max: Some(-2),
                },
            },
            ..NAME
        },
    ];
    for index in 0..INVALID_FIELDS.len() {
        assert_rejected(
            ModelDescriptor {
                fields: &INVALID_FIELDS[index..=index],
                ..ITEM
            },
            RegistrationError::InvalidValidatorBounds("name"),
        );
    }
}

#[test]
fn rejects_invalid_choices_and_relation_target() {
    const INVALID_FIELDS: &[FieldDescriptor] = &[
        FieldDescriptor {
            kind: FieldKind::Choice(&[]),
            ..NAME
        },
        FieldDescriptor {
            kind: FieldKind::Choice(&["draft", "draft"]),
            ..NAME
        },
        FieldDescriptor {
            kind: FieldKind::Choice(&["draft", " "]),
            ..NAME
        },
        FieldDescriptor {
            kind: FieldKind::Relation(Relation {
                target_model: "missing/invalid",
                max_lookup_results: NonZeroU32::MIN,
            }),
            ..NAME
        },
    ];
    for index in 0..INVALID_FIELDS.len() {
        let expected = if index == 3 {
            RegistrationError::InvalidRelationTarget("name")
        } else {
            RegistrationError::InvalidChoices("name")
        };
        assert_rejected(
            ModelDescriptor {
                fields: &INVALID_FIELDS[index..=index],
                ..ITEM
            },
            expected,
        );
    }
}

#[test]
fn sort_and_filter_reject_untrusted_names_and_other_capabilities() {
    let mut registry = AdminRegistry::default();
    registry.register(ITEM).unwrap();
    let model = registry.model(ITEM.slug).unwrap();
    for (capability, allowed, other_capability) in [
        (FieldCapability::Sort, "name", "state"),
        (FieldCapability::Filter, "state", "name"),
    ] {
        assert_eq!(
            model.resolve_field(capability, allowed).unwrap().name,
            allowed
        );
        for input in [
            "",
            "missing",
            other_capability,
            "owner",
            "Name",
            "name ",
            "name DESC",
            "state.value",
        ] {
            assert_eq!(
                model.resolve_field(capability, input),
                Err(LookupError::FieldUnavailable(capability))
            );
        }
    }
}

fn assert_rejected(descriptor: ModelDescriptor, expected: RegistrationError) {
    let mut registry = AdminRegistry::default();
    assert_eq!(registry.register(descriptor), Err(expected));
    assert_eq!(registry.models().count(), 0);
    assert_eq!(
        registry.model(descriptor.slug).err(),
        Some(LookupError::ModelUnavailable)
    );
}

const fn only(capability: FieldCapability, names: &'static [&'static str]) -> FieldCapabilities {
    let mut capabilities = FieldCapabilities {
        list: &[],
        detail: &[],
        search: &[],
        filter: &[],
        sort: &[],
        editable: &[],
        read_only: &[],
    };
    match capability {
        FieldCapability::List => capabilities.list = names,
        FieldCapability::Detail => capabilities.detail = names,
        FieldCapability::Search => capabilities.search = names,
        FieldCapability::Filter => capabilities.filter = names,
        FieldCapability::Sort => capabilities.sort = names,
        FieldCapability::Editable => capabilities.editable = names,
        FieldCapability::ReadOnly => capabilities.read_only = names,
    }
    capabilities
}
