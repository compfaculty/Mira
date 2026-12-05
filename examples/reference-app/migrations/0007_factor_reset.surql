DEFINE TABLE OVERWRITE mira_totp SCHEMAFULL
    PERMISSIONS FOR select, create, update, delete WHERE $auth.id = mira_service:reference;

DEFINE TABLE mira_factor_reset_event SCHEMAFULL
    PERMISSIONS FOR create WHERE $auth.id = mira_service:reference;
DEFINE FIELD owner ON TABLE mira_factor_reset_event TYPE record<mira_user>;
DEFINE FIELD occurred_at ON TABLE mira_factor_reset_event TYPE datetime;
