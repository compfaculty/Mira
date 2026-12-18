BEGIN;
LET $owner = (UPDATE delivery SET reset_hash=NONE,reset_until=NONE
    WHERE verified AND reset_hash=$hash AND reset_until>time::now() RETURN VALUE owner)[0];
IF $owner != NONE {
    LET $changed = UPDATE ONLY $owner SET password_hash=crypto::argon2::generate($password) RETURN VALUE id;
    IF $changed != $owner { THROW 'reset failed' };
    -- Write even if there was no session. A racing login must conflict
    -- on this same record or see the new password.
    LET $session_id = type::record('mira_session',record::id($owner));
    LET $revoked = UPSERT ONLY $session_id SET owner=$owner,token_hash=$tombstone,
        expires_at=time::now(),pending_attempts=NONE,totp_enrollment_id=NONE RETURN VALUE id;
    IF $revoked != $session_id { THROW 'session revocation failed' };
    [$owner]
} ELSE { [] };
COMMIT;
