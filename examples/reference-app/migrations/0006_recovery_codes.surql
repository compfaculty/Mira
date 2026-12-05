DEFINE FIELD recovery_hashes ON TABLE mira_totp TYPE option<array<string>>
    ASSERT $value = NONE OR array::len($value) <= 8;

DEFINE TABLE mira_recovery_event SCHEMAFULL
    PERMISSIONS FOR create WHERE $auth.id = mira_service:reference;
DEFINE FIELD owner ON TABLE mira_recovery_event TYPE record<mira_user>;
DEFINE FIELD occurred_at ON TABLE mira_recovery_event TYPE datetime;
