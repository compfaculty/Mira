DEFINE TABLE notebook SCHEMAFULL PERMISSIONS FOR select,create,update WHERE $auth.id = mira_service:reference;
DEFINE FIELD owner ON notebook TYPE record<mira_user>;
DEFINE FIELD title ON notebook TYPE string;
DEFINE FIELD viewers ON notebook TYPE array<record<mira_user>> DEFAULT [] ASSERT array::len($value)<=100;
DEFINE FIELD editors ON notebook TYPE array<record<mira_user>> DEFAULT [] ASSERT array::len($value)<=100;
