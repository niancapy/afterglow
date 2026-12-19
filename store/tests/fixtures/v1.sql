CREATE TABLE works (
    work_id INTEGER PRIMARY KEY,
    category TEXT NOT NULL CHECK (category IN ('book','screen','game')),
    title TEXT NOT NULL CHECK (trim(title) <> ''),
    creation_request_id TEXT NOT NULL UNIQUE,
    created_at_ms INTEGER NOT NULL,
    archived_at_ms INTEGER
) STRICT;

CREATE TABLE rounds (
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
CREATE UNIQUE INDEX open_round ON rounds(work_id) WHERE outcome='open';

CREATE TABLE events (
    event_id TEXT PRIMARY KEY CHECK (trim(event_id) <> ''),
    work_id INTEGER NOT NULL REFERENCES works,
    round_id INTEGER,
    replaced_round_id INTEGER UNIQUE,
    event_order INTEGER NOT NULL CHECK (event_order > 0),
    kind TEXT NOT NULL CHECK (kind IN ('start','restart','resume','progress','finish','note','archive','restore')),
    time_precision TEXT NOT NULL CHECK (time_precision IN ('instant','date','unknown')),
    occurred_at_ms INTEGER,
    occurred_on TEXT,
    submitted_at_ms INTEGER NOT NULL,
    position_scaled INTEGER CHECK (position_scaled > 0),
    note_text TEXT CHECK (trim(note_text) <> ''),
    CHECK (kind NOT IN ('start','restart','resume','progress','finish') OR round_id IS NOT NULL),
    CHECK ((kind='restart') = (replaced_round_id IS NOT NULL)),
    CHECK (replaced_round_id <> round_id),
    CHECK ((time_precision='instant') = (occurred_at_ms IS NOT NULL)),
    CHECK ((time_precision='date') = (occurred_on IS NOT NULL)),
    CHECK ((kind='progress') = (position_scaled IS NOT NULL)),
    CHECK ((kind='note') = (note_text IS NOT NULL)),
    FOREIGN KEY (work_id,round_id) REFERENCES rounds(work_id,round_id),
    FOREIGN KEY (work_id,replaced_round_id) REFERENCES rounds(work_id,round_id),
    UNIQUE (work_id,event_order)
) STRICT;
CREATE UNIQUE INDEX round_start ON events(round_id) WHERE kind IN ('start','restart');
