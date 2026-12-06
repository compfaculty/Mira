DEFINE TABLE mira_admin_audit SCHEMAFULL
    PERMISSIONS FOR create WHERE $auth.id = mira_service:reference;
DEFINE FIELD principal_id ON TABLE mira_admin_audit TYPE string;
DEFINE FIELD correlation_id ON TABLE mira_admin_audit TYPE string;
DEFINE FIELD model_slug ON TABLE mira_admin_audit TYPE string;
DEFINE FIELD record_id ON TABLE mira_admin_audit TYPE option<string>;
DEFINE FIELD action ON TABLE mira_admin_audit TYPE string ASSERT $value IN ['create', 'update', 'delete'];
DEFINE FIELD occurred_at ON TABLE mira_admin_audit TYPE datetime;
DEFINE FIELD outcome ON TABLE mira_admin_audit TYPE string ASSERT $value IN ['applied', 'not_found', 'stale', 'rejected'];
DEFINE FIELD changed_fields ON TABLE mira_admin_audit TYPE array<string>;
-- CREATE output is suppressed without SELECT permission. A synchronous
-- event acknowledges the insert and the adapter consumes the receipt in
-- the same transaction. The receipt contains only the random audit ID.
DEFINE TABLE mira_admin_audit_receipt SCHEMAFULL
    PERMISSIONS FOR select, delete WHERE $auth.id = mira_service:reference;
DEFINE EVENT mira_admin_audit_receipt ON TABLE mira_admin_audit WHEN $event = 'CREATE'
    THEN (CREATE ONLY type::record('mira_admin_audit_receipt', record::id($after.id)) RETURN NONE);

DEFINE INDEX mira_item_owner ON TABLE mira_item FIELDS owner;
