-- The runtime can create ordinary users but cannot grant itself administrator rights.
ALTER TABLE mira_user PERMISSIONS
    FOR select WHERE $auth.id = mira_service:reference
    FOR create WHERE $auth.id = mira_service:reference AND is_admin = NONE
    FOR update, delete NONE;
