CREATE VIEW stg_orders AS
SELECT
  order_id,
  user_id,
  amount,
  status,
  order_date
FROM raw_orders
WHERE status != 'cancelled';
