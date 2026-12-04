DEFINE TABLE mira_service SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD password_hash ON TABLE mira_service TYPE string;
DEFINE ACCESS mira_reference_runtime ON DATABASE TYPE RECORD SIGNIN (
    SELECT * FROM mira_service
    WHERE id = mira_service:reference AND crypto::argon2::compare(password_hash, $password)
);

DEFINE TABLE OVERWRITE mira_probe SCHEMAFULL
    PERMISSIONS FOR select WHERE $auth.id = mira_service:reference;

DEFINE TABLE mira_item SCHEMAFULL
    PERMISSIONS FOR select, create, update, delete WHERE $auth.id = mira_service:reference;
DEFINE FIELD title ON TABLE mira_item TYPE string
    ASSERT string::len($value) > 0 AND string::len($value) <= 100;
