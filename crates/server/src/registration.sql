-- Version 1 invitations are single-use QR/text grants. Keep them valid
-- until expiry unless the administrator changes the registration policy.
ALTER TABLE invites ADD COLUMN method TEXT NOT NULL DEFAULT 'qr' CHECK (method IN ('qr','pin','oidc'));
ALTER TABLE invites ADD COLUMN pin_hash TEXT;
ALTER TABLE invites ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
CREATE TABLE registration(
    id INTEGER PRIMARY KEY CHECK(id=1),
    policy TEXT NOT NULL
);
INSERT INTO registration VALUES(1,'{"methods":["qr"],"oidc":null}');
PRAGMA user_version=2;
