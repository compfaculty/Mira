-- Optional operator migration. One head per scoped run and one retained turn per input.
DEFINE TABLE IF NOT EXISTS mira_agent_head SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS revision ON mira_agent_head TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS input_key ON mira_agent_head TYPE string;

DEFINE TABLE IF NOT EXISTS mira_agent_turn SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS revision ON mira_agent_turn TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS payload ON mira_agent_turn TYPE bytes;
DEFINE FIELD IF NOT EXISTS history ON mira_agent_turn TYPE bytes;
DEFINE FIELD IF NOT EXISTS tool_name ON mira_agent_turn TYPE string;
DEFINE FIELD IF NOT EXISTS tool_version ON mira_agent_turn TYPE int ASSERT $value > 0;
DEFINE FIELD IF NOT EXISTS arguments ON mira_agent_turn TYPE bytes;
DEFINE FIELD IF NOT EXISTS phase ON mira_agent_turn TYPE string
    ASSERT $value IN ['pending', 'dispatched', 'revoked', 'completed'];
DEFINE FIELD IF NOT EXISTS receipt ON mira_agent_turn TYPE option<bytes>;
