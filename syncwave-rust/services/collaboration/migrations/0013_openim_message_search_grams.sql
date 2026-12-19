-- openim-im-parity task 8.10: forward migration for indexed substring search.
-- Adds immutable case-fold/gram SQL functions and a GIN array index over the
-- derived message_search_documents projection. No extension, new table, FK,
-- UUID, trigger, data rewrite or legacy-version branch is introduced. The
-- functions are used by the search API to obtain an indexable containment
-- predicate, followed by an exact folded substr recheck for correctness.

CREATE FUNCTION syncwave_search_fold(input text)
RETURNS text
LANGUAGE sql
IMMUTABLE
STRICT
PARALLEL SAFE
AS $$
    SELECT replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(lower(input), 'ß', 'ss'), 'ς', 'σ'), 'µ', 'μ'), 'ſ', 's'), 'ﬀ', 'ff'), 'ﬁ', 'fi'), 'ﬂ', 'fl'), 'ﬃ', 'ffi'), 'ﬄ', 'ffl'), 'ﬅ', 'st'), 'ﬆ', 'st'), 'և', 'եւ'), 'ŉ', 'ʼn'), 'ǰ', 'ǰ'), 'ΐ', 'ΐ'), 'ΰ', 'ΰ'), 'ϐ', 'β'), 'ϑ', 'θ'), 'ϕ', 'φ'), 'ϖ', 'π'), 'ϰ', 'κ'), 'ϱ', 'ρ'), 'ϵ', 'ε'), 'ϲ', 'σ')
$$;

CREATE FUNCTION syncwave_search_document_grams(input text)
RETURNS text[]
LANGUAGE sql
IMMUTABLE
STRICT
PARALLEL SAFE
AS $$
    WITH folded AS (SELECT public.syncwave_search_fold(input) AS value),
    grams AS (
        SELECT substr(value, i, 1) AS gram
        FROM folded, generate_series(1, char_length(value)) AS i
        UNION
        SELECT substr(value, i, 2)
        FROM folded, generate_series(1, char_length(value) - 1) AS i
        UNION
        SELECT substr(value, i, 3)
        FROM folded, generate_series(1, char_length(value) - 2) AS i
    )
    SELECT COALESCE(array_agg(gram), '{}'::text[]) FROM grams
$$;

CREATE FUNCTION syncwave_search_query_grams(input text)
RETURNS text[]
LANGUAGE sql
IMMUTABLE
STRICT
PARALLEL SAFE
AS $$
    WITH folded AS (SELECT public.syncwave_search_fold(input) AS value)
    SELECT CASE
        WHEN char_length(value) <= 2 THEN ARRAY[value]
        ELSE (
            SELECT COALESCE(array_agg(DISTINCT substr(value, i, 3)), '{}'::text[])
            FROM generate_series(1, char_length(value) - 2) AS i
        )
    END
    FROM folded
$$;

REVOKE ALL ON FUNCTION syncwave_search_fold(text) FROM PUBLIC;
REVOKE ALL ON FUNCTION syncwave_search_document_grams(text) FROM PUBLIC;
REVOKE ALL ON FUNCTION syncwave_search_query_grams(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION syncwave_search_fold(text) TO syncwave_collaboration_runtime;
GRANT EXECUTE ON FUNCTION syncwave_search_document_grams(text) TO syncwave_collaboration_runtime;
GRANT EXECUTE ON FUNCTION syncwave_search_query_grams(text) TO syncwave_collaboration_runtime;

CREATE INDEX message_search_documents_grams_idx
    ON message_search_documents
    USING GIN (public.syncwave_search_document_grams(content));
