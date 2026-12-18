DEFINE TABLE api_key SCHEMAFULL PERMISSIONS FOR select,create,update,delete WHERE $auth.id = mira_service:reference;
DEFINE FIELD owner ON api_key TYPE record<mira_user>;
DEFINE FIELD digest ON api_key TYPE string;
DEFINE INDEX key_digest ON api_key FIELDS digest UNIQUE;
DEFINE INDEX key_owner ON api_key FIELDS owner;
DEFINE FIELD writable ON api_key TYPE bool;
DEFINE FIELD expires_at ON api_key TYPE datetime;
DEFINE FIELD counter ON api_key TYPE int DEFAULT 0;
