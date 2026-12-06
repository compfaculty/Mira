-- Apply as a versioned operator migration. The worker uses a trusted database principal.
DEFINE TABLE IF NOT EXISTS mira_job SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS kind ON mira_job TYPE string;
DEFINE FIELD IF NOT EXISTS definition ON mira_job TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS payload ON mira_job TYPE bytes;
DEFINE FIELD IF NOT EXISTS progress ON mira_job TYPE object;
DEFINE FIELD IF NOT EXISTS progress.state ON mira_job TYPE string;
DEFINE FIELD IF NOT EXISTS progress.attempt ON mira_job TYPE int;
DEFINE FIELD IF NOT EXISTS progress.budget_start ON mira_job TYPE int;
DEFINE FIELD IF NOT EXISTS progress.attempt_limit ON mira_job TYPE int;
DEFINE FIELD IF NOT EXISTS progress.ready_at ON mira_job TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS progress.expires_at ON mira_job TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS progress.deadline_at ON mira_job TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS progress.failure ON mira_job TYPE option<string>;
DEFINE FIELD IF NOT EXISTS revision ON mira_job TYPE int;
DEFINE INDEX IF NOT EXISTS mira_job_claim ON mira_job FIELDS progress.state, kind, progress.ready_at;
DEFINE INDEX IF NOT EXISTS mira_job_expiry ON mira_job FIELDS progress.state, progress.expires_at;

DEFINE TABLE IF NOT EXISTS mira_job_sequence SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS current ON mira_job_sequence TYPE int;
INSERT IGNORE INTO mira_job_sequence { id: mira_job_sequence:jobs, current: 0 };

DEFINE TABLE IF NOT EXISTS mira_job_enqueue SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS job ON mira_job_enqueue TYPE record<mira_job>;

DEFINE TABLE IF NOT EXISTS mira_job_effect SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS job ON mira_job_effect TYPE record<mira_job>;
DEFINE FIELD IF NOT EXISTS effect_key ON mira_job_effect TYPE string;
DEFINE FIELD IF NOT EXISTS payload ON mira_job_effect TYPE bytes;

DEFINE TABLE IF NOT EXISTS mira_job_redrive SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS job ON mira_job_redrive TYPE record<mira_job>;
DEFINE FIELD IF NOT EXISTS attempt ON mira_job_redrive TYPE int;
DEFINE FIELD IF NOT EXISTS attempt_limit ON mira_job_redrive TYPE int;
DEFINE FIELD IF NOT EXISTS actor ON mira_job_redrive TYPE string;
DEFINE FIELD IF NOT EXISTS reason ON mira_job_redrive TYPE string;
DEFINE FIELD IF NOT EXISTS requeued_at ON mira_job_redrive TYPE datetime;
