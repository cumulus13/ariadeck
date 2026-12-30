-- History, speed samples and schedules belong to one aria2 server.
ALTER TABLE downloads ADD COLUMN server TEXT NOT NULL DEFAULT 'default';
CREATE INDEX downloads_server_idx ON downloads (server, updated_at DESC);
ALTER TABLE speed_samples ADD COLUMN server TEXT NOT NULL DEFAULT 'default';
ALTER TABLE speed_samples DROP CONSTRAINT speed_samples_pkey;
ALTER TABLE speed_samples ADD PRIMARY KEY (server, at);
ALTER TABLE schedules ADD COLUMN server TEXT NOT NULL DEFAULT 'default';
