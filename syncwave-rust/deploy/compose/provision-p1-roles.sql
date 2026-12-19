\set ON_ERROR_STOP on
\getenv identity_migrator_password IDENTITY_MIGRATOR_PASSWORD
\getenv collaboration_migrator_password COLLABORATION_MIGRATOR_PASSWORD
\getenv files_password FILES_DB_PASSWORD
\getenv files_migrator_password FILES_MIGRATOR_PASSWORD
\getenv social_password SOCIAL_DB_PASSWORD
\getenv social_migrator_password SOCIAL_MIGRATOR_PASSWORD
\getenv notifications_password NOTIFICATIONS_DB_PASSWORD
\getenv notifications_migrator_password NOTIFICATIONS_MIGRATOR_PASSWORD

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_files_runtime'
) AS create_files_runtime \gset
\if :create_files_runtime
CREATE ROLE syncwave_files_runtime LOGIN PASSWORD :'files_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_files_runtime PASSWORD :'files_password';
\endif
ALTER ROLE syncwave_files_runtime NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_files_migrator'
) AS create_files_migrator \gset
\if :create_files_migrator
CREATE ROLE syncwave_files_migrator LOGIN PASSWORD :'files_migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_files_migrator PASSWORD :'files_migrator_password';
\endif
ALTER ROLE syncwave_files_migrator NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

SELECT NOT EXISTS (
    SELECT 1 FROM pg_database WHERE datname = 'syncwave_files'
) AS create_files_database \gset
\if :create_files_database
CREATE DATABASE syncwave_files;
\endif

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_social_runtime'
) AS create_social_runtime \gset
\if :create_social_runtime
CREATE ROLE syncwave_social_runtime LOGIN PASSWORD :'social_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_social_runtime PASSWORD :'social_password';
\endif
ALTER ROLE syncwave_social_runtime NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_social_migrator'
) AS create_social_migrator \gset
\if :create_social_migrator
CREATE ROLE syncwave_social_migrator LOGIN PASSWORD :'social_migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_social_migrator PASSWORD :'social_migrator_password';
\endif
ALTER ROLE syncwave_social_migrator NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

SELECT NOT EXISTS (
    SELECT 1 FROM pg_database WHERE datname = 'syncwave_social'
) AS create_social_database \gset
\if :create_social_database
CREATE DATABASE syncwave_social;
\endif

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_notifications_runtime'
) AS create_notifications_runtime \gset
\if :create_notifications_runtime
CREATE ROLE syncwave_notifications_runtime LOGIN PASSWORD :'notifications_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_notifications_runtime PASSWORD :'notifications_password';
\endif
ALTER ROLE syncwave_notifications_runtime NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_notifications_migrator'
) AS create_notifications_migrator \gset
\if :create_notifications_migrator
CREATE ROLE syncwave_notifications_migrator LOGIN PASSWORD :'notifications_migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_notifications_migrator PASSWORD :'notifications_migrator_password';
\endif
ALTER ROLE syncwave_notifications_migrator NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

SELECT NOT EXISTS (
    SELECT 1 FROM pg_database WHERE datname = 'syncwave_notifications'
) AS create_notifications_database \gset
\if :create_notifications_database
CREATE DATABASE syncwave_notifications;
\endif

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_identity_migrator'
) AS create_identity_migrator \gset
\if :create_identity_migrator
CREATE ROLE syncwave_identity_migrator LOGIN PASSWORD :'identity_migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_identity_migrator PASSWORD :'identity_migrator_password';
\endif

SELECT NOT EXISTS (
    SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_collaboration_migrator'
) AS create_collaboration_migrator \gset
\if :create_collaboration_migrator
CREATE ROLE syncwave_collaboration_migrator LOGIN PASSWORD :'collaboration_migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\else
ALTER ROLE syncwave_collaboration_migrator PASSWORD :'collaboration_migrator_password';
\endif

ALTER ROLE syncwave_identity_migrator NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
ALTER ROLE syncwave_collaboration_migrator NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

REVOKE CONNECT ON DATABASE syncwave_identity FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_collaboration FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_files FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_social FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_notifications FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_fixture_admin FROM PUBLIC;
REVOKE CONNECT ON DATABASE postgres FROM PUBLIC;
REVOKE CONNECT ON DATABASE template1 FROM PUBLIC;
REVOKE TEMP ON DATABASE syncwave_identity FROM PUBLIC;
REVOKE TEMP ON DATABASE syncwave_collaboration FROM PUBLIC;
REVOKE TEMP ON DATABASE syncwave_files FROM PUBLIC;
REVOKE TEMP ON DATABASE syncwave_social FROM PUBLIC;
REVOKE TEMP ON DATABASE syncwave_notifications FROM PUBLIC;

GRANT CONNECT ON DATABASE syncwave_identity TO syncwave_identity_runtime, syncwave_identity_migrator;
GRANT CONNECT ON DATABASE syncwave_collaboration TO syncwave_collaboration_runtime, syncwave_collaboration_migrator;
GRANT CONNECT ON DATABASE syncwave_files TO syncwave_files_runtime, syncwave_files_migrator;
GRANT CONNECT ON DATABASE syncwave_social TO syncwave_social_runtime, syncwave_social_migrator;
GRANT CONNECT ON DATABASE syncwave_notifications TO syncwave_notifications_runtime, syncwave_notifications_migrator;

\connect syncwave_identity
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_identity_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO syncwave_identity_migrator;

\connect syncwave_collaboration
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_collaboration_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO syncwave_collaboration_migrator;

\connect syncwave_files
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_files_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO syncwave_files_migrator;

\connect syncwave_social
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_social_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO syncwave_social_migrator;

\connect syncwave_notifications
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_notifications_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO syncwave_notifications_migrator;
