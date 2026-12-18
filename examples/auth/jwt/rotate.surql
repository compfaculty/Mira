-- A known spent token invalidates the entire family. A random guess does not.
UPDATE $family SET
    revoked = ($old IN spent OR array::len(spent)>=32),
    spent = IF revoked { spent } ELSE { array::append(spent,$old) },
    current_hash = IF revoked { current_hash } ELSE { $new }
WHERE !revoked AND expires_at > time::now() AND owner.id != NONE
    AND (current_hash = $old OR $old IN spent)
RETURN revoked, record::id(owner) AS subject;
