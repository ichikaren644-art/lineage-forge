CREATE VIEW stg_payments AS
SELECT
  payment_id,
  order_id,
  provider,
  paid_amount,
  paid_at
FROM raw_payments;
