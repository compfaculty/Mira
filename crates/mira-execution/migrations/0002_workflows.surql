-- Apply after 0001_jobs as a versioned operator migration.
DEFINE FIELD IF NOT EXISTS workflow_owned ON mira_job TYPE option<bool>;
-- Also fence a legacy job writer that does not inspect workflow_owned.
DEFINE EVENT IF NOT EXISTS mira_workflow_terminal_job ON mira_job
    WHEN $event = 'UPDATE' AND $before.workflow_owned = true
        AND $before.progress.state IN ['succeeded', 'failed', 'cancelled']
        AND $after.progress.state != $before.progress.state
    THEN { THROW 'workflow-owned job is terminal'; };

DEFINE TABLE IF NOT EXISTS mira_workflow SCHEMAFULL PERMISSIONS NONE;
DEFINE TABLE IF NOT EXISTS mira_workflow_checkpoint SCHEMAFULL PERMISSIONS NONE;
DEFINE TABLE IF NOT EXISTS mira_workflow_event SCHEMAFULL PERMISSIONS NONE;

DEFINE FIELD IF NOT EXISTS name ON mira_workflow TYPE string;
DEFINE FIELD IF NOT EXISTS version ON mira_workflow TYPE int;
DEFINE FIELD IF NOT EXISTS plan ON mira_workflow TYPE array<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS phase ON mira_workflow TYPE string;
DEFINE FIELD IF NOT EXISTS cursor ON mira_workflow TYPE int;
DEFINE FIELD IF NOT EXISTS active_job ON mira_workflow TYPE option<record<mira_job>>;
DEFINE FIELD IF NOT EXISTS revision ON mira_workflow TYPE int;
DEFINE INDEX IF NOT EXISTS mira_workflow_phase ON mira_workflow FIELDS phase;

DEFINE FIELD IF NOT EXISTS run ON mira_workflow_checkpoint TYPE record<mira_workflow>;
DEFINE FIELD IF NOT EXISTS step ON mira_workflow_checkpoint TYPE int;
DEFINE FIELD IF NOT EXISTS job ON mira_workflow_checkpoint TYPE option<record<mira_job>>;
DEFINE FIELD IF NOT EXISTS outcome ON mira_workflow_checkpoint TYPE option<string>;
DEFINE FIELD IF NOT EXISTS event ON mira_workflow_checkpoint TYPE option<record<mira_workflow_event>>;

DEFINE FIELD IF NOT EXISTS run ON mira_workflow_event TYPE record<mira_workflow>;
DEFINE FIELD IF NOT EXISTS step ON mira_workflow_event TYPE int;
DEFINE FIELD IF NOT EXISTS event_id ON mira_workflow_event TYPE string;
DEFINE FIELD IF NOT EXISTS name ON mira_workflow_event TYPE string;
DEFINE FIELD IF NOT EXISTS payload ON mira_workflow_event TYPE bytes;
