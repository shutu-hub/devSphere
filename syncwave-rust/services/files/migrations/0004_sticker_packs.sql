CREATE TABLE sticker_packs (
    id           bigint PRIMARY KEY CHECK (id > 0),
    slug         text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(slug) <= 64),
    title        text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 40),
    source       text NOT NULL CHECK (source ~ '^[0-9a-f]{40}$'),
    license      text NOT NULL CHECK (license = 'MIT'),
    item_count   smallint NOT NULL CHECK (item_count BETWEEN 1 AND 24),
    published_at timestamptz
);

CREATE INDEX sticker_packs_published_idx ON sticker_packs (id) WHERE published_at IS NOT NULL;

CREATE TABLE sticker_pack_items (
    pack_id       bigint NOT NULL CHECK (pack_id > 0),
    slug          text NOT NULL CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(slug) <= 64),
    file_id       bigint NOT NULL UNIQUE CHECK (file_id > 0),
    title         text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 40),
    keywords      text[] NOT NULL CHECK (cardinality(keywords) BETWEEN 0 AND 12),
    position      smallint NOT NULL CHECK (position BETWEEN 0 AND 23),
    sha256        text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    PRIMARY KEY (pack_id, slug),
    UNIQUE (pack_id, position)
);

GRANT SELECT, INSERT ON sticker_packs, sticker_pack_items TO syncwave_files_runtime;
GRANT UPDATE (published_at) ON sticker_packs TO syncwave_files_runtime;
