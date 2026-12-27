CREATE TABLE users (
  id SERIAL PRIMARY KEY,
  username TEXT NOT NULL UNIQUE,
  password_hash TEXT NOT NULL
);
CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY,
  user_id INT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  expires_at TIMESTAMPTZ NOT NULL
);
CREATE TABLE app_settings (
  id INT PRIMARY KEY CHECK (id = 1),
  data JSONB NOT NULL
);
CREATE FUNCTION notify_settings_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM pg_notify('settings_changed', '');
  RETURN NEW;
END $$;
CREATE TRIGGER app_settings_notify AFTER INSERT OR UPDATE ON app_settings
  FOR EACH ROW EXECUTE FUNCTION notify_settings_changed();
CREATE TABLE app_state (key TEXT PRIMARY KEY, value JSONB NOT NULL);
CREATE TABLE downloads (
  gid TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  uris TEXT[] NOT NULL DEFAULT '{}',
  dir TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL,
  total BIGINT NOT NULL DEFAULT 0,
  completed BIGINT NOT NULL DEFAULT 0,
  uploaded BIGINT NOT NULL DEFAULT 0,
  error TEXT NOT NULL DEFAULT '',
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  finished_at TIMESTAMPTZ
);
CREATE INDEX downloads_updated_idx ON downloads (updated_at DESC);
CREATE TABLE speed_samples (
  at TIMESTAMPTZ PRIMARY KEY DEFAULT now(),
  down BIGINT NOT NULL,
  up BIGINT NOT NULL
);
CREATE TABLE schedules (
  id BIGSERIAL PRIMARY KEY,
  name TEXT NOT NULL,
  uris TEXT[] NOT NULL,
  options JSONB NOT NULL DEFAULT '{}',
  run_at TIMESTAMPTZ NOT NULL,
  repeat_secs BIGINT CHECK (repeat_secs IS NULL OR repeat_secs >= 60),
  enabled BOOLEAN NOT NULL DEFAULT TRUE,
  last_run TIMESTAMPTZ,
  last_error TEXT NOT NULL DEFAULT ''
);
CREATE TABLE notification_log (
  id BIGSERIAL PRIMARY KEY,
  at TIMESTAMPTZ NOT NULL DEFAULT now(),
  event TEXT NOT NULL,
  channel TEXT NOT NULL,
  message TEXT NOT NULL,
  ok BOOLEAN NOT NULL,
  error TEXT NOT NULL DEFAULT ''
);
