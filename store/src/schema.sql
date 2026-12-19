CREATE TABLE main.works (
    work_id INTEGER PRIMARY KEY,
    category TEXT NOT NULL CHECK (category IN ('book','screen','game')),
    title TEXT NOT NULL CHECK (trim(title) <> ''),
    creation_request_id TEXT UNIQUE CHECK (trim(creation_request_id) <> ''),
    created_at_ms INTEGER NOT NULL,
    archived_at_ms INTEGER,
    source_id TEXT CHECK (trim(source_id) <> ''),
    external_id TEXT CHECK (trim(external_id) <> ''),
    source_name TEXT CHECK (trim(source_name) <> ''),
    source_snapshot_json TEXT CHECK (json_valid(source_snapshot_json) AND json_type(source_snapshot_json)='object' OR source_snapshot_json IS NULL),
    snapshot_at_ms INTEGER,
    manual_details_json TEXT CHECK (json_valid(manual_details_json) AND json_type(manual_details_json)='object' OR manual_details_json IS NULL),
    CHECK ((creation_request_id IS NOT NULL AND source_id IS NULL AND external_id IS NULL AND source_name IS NULL AND source_snapshot_json IS NULL AND snapshot_at_ms IS NULL)
        OR (creation_request_id IS NULL AND source_id IS NOT NULL AND external_id IS NOT NULL AND source_name IS NOT NULL AND source_snapshot_json IS NOT NULL AND snapshot_at_ms IS NOT NULL AND manual_details_json IS NULL)),
    UNIQUE (source_id,category,external_id)
) STRICT;

CREATE TABLE main.rounds (
    round_id INTEGER PRIMARY KEY,
    work_id INTEGER NOT NULL REFERENCES works,
    round_order INTEGER NOT NULL CHECK (round_order > 0),
    outcome TEXT NOT NULL CHECK (outcome IN ('open','completed','stopped')),
    progress_mode TEXT NOT NULL CHECK (progress_mode IN ('fixed','ongoing','off')),
    unit_label TEXT CHECK (trim(unit_label) <> ''),
    target_scaled INTEGER CHECK (target_scaled > 0),
    CHECK (progress_mode = 'off' OR unit_label IS NOT NULL),
    CHECK (progress_mode <> 'fixed' OR target_scaled IS NOT NULL),
    CHECK (progress_mode <> 'ongoing' OR outcome = 'completed' OR target_scaled IS NULL),
    UNIQUE (work_id, round_id), UNIQUE (work_id, round_order)
) STRICT;
CREATE UNIQUE INDEX main.open_round ON rounds(work_id) WHERE outcome='open';

CREATE TABLE main.events (
    event_id TEXT PRIMARY KEY CHECK (trim(event_id) <> ''),
    work_id INTEGER NOT NULL REFERENCES works,
    round_id INTEGER,
    replaced_round_id INTEGER UNIQUE,
    event_order INTEGER NOT NULL CHECK (event_order > 0),
    kind TEXT NOT NULL CHECK (kind IN ('start','restart','resume','progress','finish','note','archive','restore','game')),
    time_precision TEXT NOT NULL CHECK (time_precision IN ('instant','date','unknown')),
    occurred_at_ms INTEGER,
    occurred_on TEXT CHECK (occurred_on IS NULL OR (occurred_on GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]' AND date(occurred_on,'+0 days') IS occurred_on)),
    submitted_at_ms INTEGER NOT NULL,
    position_scaled INTEGER CHECK (position_scaled > 0),
    note_text TEXT CHECK (trim(note_text) <> ''),
    completion_kind TEXT CHECK (completion_kind IN ('manual','reached','retargeted','filled')),
    retargeted_at_ms INTEGER,
    CHECK (kind NOT IN ('start','restart','resume','progress','finish','game') OR round_id IS NOT NULL),
    CHECK ((kind='restart') = (replaced_round_id IS NOT NULL)),
    CHECK (replaced_round_id <> round_id),
    CHECK ((time_precision='instant') = (occurred_at_ms IS NOT NULL)),
    CHECK ((time_precision='date') = (occurred_on IS NOT NULL)),
    CHECK (kind IN ('start','finish') OR time_precision='instant'),
    CHECK ((kind='progress') = (position_scaled IS NOT NULL)),
    CHECK ((kind='note') = (note_text IS NOT NULL)),
    CHECK ((kind='finish') = (completion_kind IS 'manual')),
    CHECK (completion_kind IS NULL OR kind IN ('finish','progress')),
    CHECK ((completion_kind IS 'retargeted') = (retargeted_at_ms IS NOT NULL)),
    CHECK (retargeted_at_ms >= submitted_at_ms),
    FOREIGN KEY (work_id,round_id) REFERENCES rounds(work_id,round_id),
    FOREIGN KEY (work_id,replaced_round_id) REFERENCES rounds(work_id,round_id),
    UNIQUE (work_id,event_order)
) STRICT;
CREATE UNIQUE INDEX main.round_start ON events(round_id) WHERE kind IN ('start','restart');
CREATE UNIQUE INDEX main.round_completion ON events(round_id) WHERE completion_kind IS NOT NULL;

CREATE TABLE main.game_works (
    work_id INTEGER PRIMARY KEY REFERENCES works ON DELETE CASCADE,
    total_tenths INTEGER CHECK (total_tenths >= 0),
    platforms_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(platforms_json) AND json_type(platforms_json)='array')
) STRICT;
CREATE TABLE main.game_rounds (
    work_id INTEGER NOT NULL,
    round_id INTEGER PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    unlocked INTEGER NOT NULL CHECK (unlocked BETWEEN 0 AND 9007199254740991),
    total INTEGER CHECK (total BETWEEN 1 AND 9007199254740991 AND unlocked <= total),
    FOREIGN KEY (work_id,round_id) REFERENCES rounds(work_id,round_id) ON DELETE CASCADE
) STRICT;
CREATE TABLE main.game_requests (
    work_id INTEGER NOT NULL REFERENCES works ON DELETE CASCADE,
    request_id TEXT PRIMARY KEY CHECK (trim(request_id) <> ''),
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json) AND json_type(payload_json)='object')
) STRICT;
CREATE TABLE main.game_events (
    work_id INTEGER NOT NULL,
    round_id INTEGER NOT NULL,
    request_id TEXT PRIMARY KEY REFERENCES game_requests(request_id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    cleared INTEGER NOT NULL CHECK (cleared IN (0,1)),
    all_achievements INTEGER NOT NULL CHECK (all_achievements IN (0,1)),
    unlocked INTEGER CHECK (unlocked BETWEEN 0 AND 9007199254740991),
    total INTEGER CHECK (total IS NULL OR (unlocked IS NOT NULL AND total BETWEEN 1 AND 9007199254740991 AND unlocked <= total)),
    CHECK (cleared OR all_achievements OR unlocked IS NOT NULL),
    FOREIGN KEY (request_id) REFERENCES events(event_id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (work_id,round_id) REFERENCES rounds(work_id,round_id) ON DELETE CASCADE
) STRICT;
CREATE UNIQUE INDEX main.game_cleared ON game_events(round_id) WHERE cleared=1;
CREATE UNIQUE INDEX main.game_all_achievements ON game_events(round_id) WHERE all_achievements=1;

CREATE TABLE main.assets (
    work_id INTEGER NOT NULL REFERENCES works,
    asset_key TEXT NOT NULL CHECK (trim(asset_key) <> ''),
    role TEXT NOT NULL CHECK (trim(role) <> ''),
    media_type TEXT NOT NULL CHECK (trim(media_type) <> ''),
    source_url TEXT,
    content BLOB NOT NULL CHECK (length(content) > 0),
    CHECK ((asset_key='cover') = (role='cover')),
    PRIMARY KEY (work_id,asset_key)
) STRICT;
