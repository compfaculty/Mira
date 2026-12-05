DEFINE TABLE mira_login_budget SCHEMAFULL
    PERMISSIONS FOR select, create, update WHERE $auth.id = mira_service:reference;
DEFINE FIELD next_at ON TABLE mira_login_budget TYPE datetime;
CREATE ONLY mira_login_budget:global SET next_at = d'1970-01-01T00:00:00Z';
