-- Optional after 0004. Keep these records with their scoped calls and checkpoints.
DEFINE TABLE IF NOT EXISTS mira_agent_response SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS request_binding ON mira_agent_call TYPE option<bytes>;
DEFINE FIELD IF NOT EXISTS response ON mira_agent_response TYPE bytes;
