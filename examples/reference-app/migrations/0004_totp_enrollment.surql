DEFINE TABLE mira_totp SCHEMAFULL
    PERMISSIONS FOR select, create, update WHERE $auth.id = mira_service:reference;
DEFINE FIELD ciphertext ON TABLE mira_totp TYPE string;
DEFINE FIELD enrollment_id ON TABLE mira_totp TYPE string;
DEFINE FIELD session_hash ON TABLE mira_totp TYPE option<string>;
DEFINE FIELD expires_at ON TABLE mira_totp TYPE option<datetime>;
DEFINE FIELD attempts ON TABLE mira_totp TYPE int ASSERT $value >= 0 AND $value <= 5;
DEFINE FIELD verified_at ON TABLE mira_totp TYPE option<datetime>;
DEFINE FIELD last_step ON TABLE mira_totp TYPE option<int>;
