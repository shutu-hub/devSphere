\set ON_ERROR_STOP on
\getenv identity_password IDENTITY_DB_PASSWORD
\getenv collaboration_password COLLABORATION_DB_PASSWORD
\getenv files_password FILES_DB_PASSWORD
\getenv social_password SOCIAL_DB_PASSWORD
\getenv notifications_password NOTIFICATIONS_DB_PASSWORD
CREATE ROLE syncwave_identity_runtime LOGIN PASSWORD :'identity_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_collaboration_runtime LOGIN PASSWORD :'collaboration_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_files_runtime LOGIN PASSWORD :'files_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_social_runtime LOGIN PASSWORD :'social_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_notifications_runtime LOGIN PASSWORD :'notifications_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE DATABASE syncwave_identity;
CREATE DATABASE syncwave_collaboration;
CREATE DATABASE syncwave_files;
CREATE DATABASE syncwave_social;
CREATE DATABASE syncwave_notifications;
REVOKE CONNECT ON DATABASE syncwave_identity FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_collaboration FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_files FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_social FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_notifications FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_fixture_admin FROM PUBLIC;
REVOKE CONNECT ON DATABASE postgres FROM PUBLIC;
REVOKE CONNECT ON DATABASE template1 FROM PUBLIC;
GRANT CONNECT ON DATABASE syncwave_identity TO syncwave_identity_runtime;
GRANT CONNECT ON DATABASE syncwave_collaboration TO syncwave_collaboration_runtime;
GRANT CONNECT ON DATABASE syncwave_files TO syncwave_files_runtime;
GRANT CONNECT ON DATABASE syncwave_social TO syncwave_social_runtime;
GRANT CONNECT ON DATABASE syncwave_notifications TO syncwave_notifications_runtime;
\connect syncwave_identity
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_identity_runtime;
\connect syncwave_collaboration
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_collaboration_runtime;
\connect syncwave_files
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_files_runtime;
\connect syncwave_social
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_social_runtime;
\connect syncwave_notifications
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_notifications_runtime;
