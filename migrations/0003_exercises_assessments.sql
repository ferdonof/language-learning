CREATE TABLE exercises (
    id                INTEGER PRIMARY KEY,
    error_id          TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN ('fix', 'fill')),
    prompt            TEXT NOT NULL,
    answer            TEXT NOT NULL,
    hint              TEXT NOT NULL DEFAULT '',
    box               INTEGER NOT NULL DEFAULT 0,
    attempts          INTEGER NOT NULL DEFAULT 0,
    correct           INTEGER NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL,
    due_at            INTEGER NOT NULL,
    last_practiced_at INTEGER,
    UNIQUE (error_id, kind)
);

CREATE INDEX idx_exercises_due ON exercises(due_at);

CREATE TABLE assessments (
    id          INTEGER PRIMARY KEY,
    task_id     TEXT NOT NULL,
    taken_at    INTEGER NOT NULL,
    model       TEXT NOT NULL,
    answer      TEXT NOT NULL,
    word_count  INTEGER NOT NULL,
    corrections TEXT NOT NULL
);

CREATE INDEX idx_assessments_task ON assessments(task_id, taken_at);
