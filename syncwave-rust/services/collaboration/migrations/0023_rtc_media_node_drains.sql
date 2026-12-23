CREATE TABLE rtc_media_node_drains (
    node_id text PRIMARY KEY CHECK (node_id ~ '^[A-Za-z0-9_-]{1,64}$'),
    drained_at timestamptz NOT NULL DEFAULT statement_timestamp()
);

CREATE FUNCTION rtc_lock_media_placement_for_drain() RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog
AS $$
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended('syncwave:rtc:media-placement', 0));
    RETURN NULL;
END;
$$;

CREATE TRIGGER rtc_media_node_drains_serialize
    BEFORE INSERT OR UPDATE OR DELETE OR TRUNCATE ON rtc_media_node_drains
    FOR EACH STATEMENT EXECUTE FUNCTION rtc_lock_media_placement_for_drain();

GRANT SELECT ON rtc_media_node_drains TO syncwave_collaboration_runtime;
