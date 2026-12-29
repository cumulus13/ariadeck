CREATE TABLE download_samples (
  gid TEXT NOT NULL,
  at TIMESTAMPTZ NOT NULL DEFAULT now(),
  down BIGINT NOT NULL,
  up BIGINT NOT NULL,
  PRIMARY KEY (gid, at)
);
CREATE INDEX download_samples_at_idx ON download_samples (at);
