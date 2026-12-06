CREATE VIEW fct_revenue AS
SELECT
  o.order_id,
  o.user_id,
  u.name AS customer_name,
  u.plan,
  o.amount AS order_amount,
  p.paid_amount,
  p.provider,
  o.order_date
FROM stg_orders o
JOIN stg_users u ON o.user_id = u.user_id
LEFT JOIN stg_payments p ON o.order_id = p.order_id;
