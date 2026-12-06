CREATE VIEW stg_users AS
SELECT
  id AS user_id,
  name,
  email,
  plan,
  created_at
FROM raw_users;
