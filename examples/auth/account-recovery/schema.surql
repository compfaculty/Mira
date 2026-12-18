-- This private database has no administrator accounts. The runtime may
-- replace a password, but it may not change usernames or administrator flags.
ALTER TABLE mira_user PERMISSIONS
    FOR select WHERE $auth.id=mira_service:reference
    FOR create WHERE $auth.id=mira_service:reference AND is_admin=NONE
    FOR update WHERE $auth.id=mira_service:reference AND is_admin=NONE
    FOR delete NONE;
ALTER FIELD username ON mira_user PERMISSIONS FOR select,create FULL FOR update NONE;
ALTER FIELD is_admin ON mira_user PERMISSIONS FOR select,create FULL FOR update NONE;

DEFINE TABLE delivery SCHEMAFULL PERMISSIONS FOR select,create,update WHERE $auth.id=mira_service:reference;
DEFINE FIELD owner ON delivery TYPE record<mira_user>;
DEFINE FIELD verified ON delivery TYPE bool DEFAULT false;
DEFINE FIELD proof ON delivery TYPE option<string>;
DEFINE FIELD deadline ON delivery TYPE option<datetime>;
DEFINE FIELD reset_hash ON delivery TYPE option<string>;
DEFINE FIELD reset_until ON delivery TYPE option<datetime>;
DEFINE INDEX verified_owner ON delivery FIELDS owner UNIQUE;
