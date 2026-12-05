DEFINE FIELD totp_enrollment_id ON TABLE mira_session TYPE option<string>;
DEFINE FIELD pending_attempts ON TABLE mira_session TYPE option<int> ASSERT
    $value = NONE OR ($value >= 0 AND $value <= 5);
