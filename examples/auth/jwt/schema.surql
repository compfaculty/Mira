DEFINE TABLE token_family SCHEMAFULL PERMISSIONS FOR select,create,update,delete WHERE $auth.id = mira_service:reference;
DEFINE FIELD owner ON token_family TYPE record<mira_user>;
DEFINE FIELD current_hash ON token_family TYPE string;
DEFINE FIELD spent ON token_family TYPE array<string> DEFAULT [] ASSERT array::len($value)<=32;
DEFINE FIELD expires_at ON token_family TYPE datetime;
DEFINE FIELD revoked ON token_family TYPE bool DEFAULT false;
