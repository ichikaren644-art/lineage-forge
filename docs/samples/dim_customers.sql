CREATE VIEW dim_customers AS
SELECT
  u.user_id,
  u.name,
  u.email,
  u.plan,
  u.created_at,
  COUNT(o.order_id) AS lifetime_orders,
  SUM(o.amount) AS lifetime_revenue
FROM stg_users u
LEFT JOIN stg_orders o ON u.user_id = o.user_id
GROUP BY 1,2,3,4,5;
