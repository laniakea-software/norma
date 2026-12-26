-- Example migration, run automatically on database open (refinery, embedded via core/migrations.rs).
-- Replace it with your app's data model, or delete it if you don't need a table yet.
CREATE TABLE app_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
