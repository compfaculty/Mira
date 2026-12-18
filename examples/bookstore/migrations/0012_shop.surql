DEFINE TABLE category SCHEMAFULL PERMISSIONS FOR select, create, update WHERE $auth.id = mira_service:reference;
DEFINE FIELD label ON category TYPE string;
DEFINE FIELD active ON category TYPE bool;
DEFINE INDEX category_label ON category FIELDS label UNIQUE;

DEFINE TABLE book SCHEMAFULL PERMISSIONS FOR select, create, update WHERE $auth.id = mira_service:reference;
DEFINE FIELD title ON book TYPE string;
DEFINE FIELD author ON book TYPE string;
DEFINE FIELD description ON book TYPE string;
DEFINE FIELD category ON book TYPE record<category> ASSERT $value.id != NONE;
DEFINE FIELD cents ON book TYPE int ASSERT $value IN 1..=10000000;
DEFINE FIELD stock ON book TYPE int ASSERT $value IN 0..=100000;
DEFINE FIELD active ON book TYPE bool;

-- One cart per user. Every edit rotates its checkout key.
DEFINE TABLE cart SCHEMAFULL PERMISSIONS FOR select, create, update WHERE $auth.id = mira_service:reference;
DEFINE FIELD revision ON cart TYPE string;
DEFINE FIELD lines ON cart TYPE array<object> ASSERT array::len($value) <= 25;
DEFINE FIELD lines.*.product ON cart TYPE record<book>;
DEFINE FIELD lines.*.quantity ON cart TYPE int ASSERT $value IN 1..=20;

DEFINE TABLE purchase SCHEMAFULL PERMISSIONS FOR select, create, update WHERE $auth.id = mira_service:reference;
DEFINE FIELD customer ON purchase TYPE record<mira_user>;
DEFINE FIELD placed ON purchase TYPE datetime DEFAULT time::now();
DEFINE FIELD total ON purchase TYPE int ASSERT $value > 0;
DEFINE FIELD fulfillment ON purchase TYPE string ASSERT $value IN ['declined','paid','shipped'];
DEFINE FIELD lines ON purchase TYPE array<object> ASSERT array::len($value) <= 25;
DEFINE FIELD lines.*.product ON purchase TYPE record<book>;
DEFINE FIELD lines.*.quantity ON purchase TYPE int;
DEFINE FIELD lines.*.title ON purchase TYPE string;
DEFINE FIELD lines.*.cents ON purchase TYPE int;
DEFINE INDEX history ON purchase FIELDS customer, placed;

DEFINE TABLE payment SCHEMAFULL PERMISSIONS FOR select, create WHERE $auth.id = mira_service:reference;
DEFINE FIELD purchase ON payment TYPE record<purchase>;
DEFINE FIELD amount ON payment TYPE int;
DEFINE FIELD outcome ON payment TYPE string ASSERT $value IN ['approved','declined'];
DEFINE INDEX one_payment ON payment FIELDS purchase UNIQUE;
