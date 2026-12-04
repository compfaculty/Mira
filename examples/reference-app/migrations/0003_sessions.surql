DEFINE TABLE mira_user SCHEMAFULL
    PERMISSIONS FOR select WHERE $auth.id = mira_service:reference;
DEFINE FIELD username ON TABLE mira_user TYPE string;
DEFINE FIELD password_hash ON TABLE mira_user TYPE string;
DEFINE INDEX mira_user_username ON TABLE mira_user FIELDS username UNIQUE;

DEFINE TABLE mira_session SCHEMAFULL
    PERMISSIONS FOR select, create, update, delete WHERE $auth.id = mira_service:reference;
DEFINE FIELD owner ON TABLE mira_session TYPE record<mira_user>;
DEFINE FIELD token_hash ON TABLE mira_session TYPE string;
DEFINE FIELD expires_at ON TABLE mira_session TYPE datetime;
DEFINE INDEX mira_session_token ON TABLE mira_session FIELDS token_hash UNIQUE;

DEFINE FIELD owner ON TABLE mira_item TYPE option<record<mira_user>>;
