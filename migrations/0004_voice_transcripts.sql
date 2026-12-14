-- Literal speech-to-text output of a spoken learner message. `content` keeps the text the learner
-- finally sent (possibly edited); `transcript` keeps what the recognizer produced. NULL for typed messages.
ALTER TABLE messages ADD COLUMN transcript TEXT;
