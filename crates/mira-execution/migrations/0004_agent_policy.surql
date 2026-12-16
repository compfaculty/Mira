-- Apply after 0003. Older workers fail closed on the new phase.
DEFINE FIELD OVERWRITE phase ON mira_agent_turn TYPE string
    ASSERT $value IN ['pending', 'awaiting_approval', 'dispatched', 'revoked', 'completed'];

DEFINE TABLE IF NOT EXISTS mira_agent_consumption SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS input_key ON mira_agent_consumption TYPE string;
DEFINE FIELD IF NOT EXISTS expires ON mira_agent_consumption TYPE datetime;

DEFINE TABLE IF NOT EXISTS mira_agent_budget SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS token_limit ON mira_agent_budget TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS credit_limit ON mira_agent_budget TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS call_limit ON mira_agent_budget TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS tokens ON mira_agent_budget TYPE int ASSERT $value >= 0;
DEFINE FIELD IF NOT EXISTS credits ON mira_agent_budget TYPE int ASSERT $value >= 0;
DEFINE FIELD IF NOT EXISTS calls ON mira_agent_budget TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS pending ON mira_agent_budget TYPE option<string>;

DEFINE TABLE IF NOT EXISTS mira_agent_call SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS profile ON mira_agent_call TYPE string;
DEFINE FIELD IF NOT EXISTS input_tokens ON mira_agent_call TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS output_cap ON mira_agent_call TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS credit_cap ON mira_agent_call TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS output_tokens ON mira_agent_call TYPE option<int>;
DEFINE FIELD IF NOT EXISTS charged ON mira_agent_call TYPE option<int>;
