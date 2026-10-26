# Glyph server PostgreSQL on Orange Pi

This first production layout keeps the Glyph server and PostgreSQL on the same
Orange Pi. PostgreSQL is published only on `127.0.0.1`; reach the host through
the VPN and administer it there (or use an SSH tunnel). Do not expose port 5432
to the public internet.

## Start PostgreSQL

Install Docker Engine with the Compose plugin for the board's Linux distribution.
From the repository root, prepare the private Compose environment and start the
database:

```sh
cp deploy/postgres/.env.example deploy/postgres/.env
```

Edit `deploy/postgres/.env` and replace the example password with a long random
alphanumeric secret. Restrict that file to the service administrator. Then run:

```sh
docker compose --env-file deploy/postgres/.env -f deploy/postgres/compose.yaml up -d
```

The named volume `glyph-postgres` keeps database files across container
restarts and image updates. Keep regular off-device backups: a volume on the
same board is not a backup. PostgreSQL is intentionally not published on the
VPN interface; when remote SQL access is needed, tunnel to the host's loopback
port through the VPN.

## Configure Glyph

Set `DATABASE_URL` in the server's service environment. URL-encode the password
if it contains reserved URL characters:

```text
DATABASE_URL=postgresql://glyph:<password>@127.0.0.1:5432/glyph
DATA_DIR=/var/lib/glyph-server
```

The server creates its PostgreSQL tables on startup using a versioned migration
record and stores its iroh identity, ticket, and blob files under `DATA_DIR`.
Back up `DATA_DIR` separately from PostgreSQL. Keep both backups private.

For an initial data-directory setup, ensure the systemd service account owns
`/var/lib/glyph-server`. Start PostgreSQL before Glyph; the server exits with a
clear connection error if PostgreSQL is unavailable. Configure systemd to
restart the server after a failure and to start it after Docker. The database
and server remain on one host, so this layout improves persistence but does not
provide host-level high availability.

## Backup and restore

Take logical backups with `pg_dump` and copy them off the Orange Pi. For example,
run this on the board and then transfer the resulting file through the VPN:

```sh
docker compose --env-file deploy/postgres/.env -f deploy/postgres/compose.yaml \
  exec -T postgres pg_dump -U glyph -Fc glyph > glyph-$(date +%F).dump
```

Restore into a stopped Glyph server and an empty database using `pg_restore`,
then start Glyph and verify clients can synchronize. Test restore periodically;
having a dump alone does not demonstrate that it can be restored.
