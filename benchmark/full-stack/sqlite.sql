-- The rows, as SQLite makes them. postgres.sql makes the same ones.
WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 10000) INSERT INTO world SELECT n, 1 + (n * 7919) % 10000 FROM s;
WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 1000) INSERT INTO customers SELECT n, 'Customer ' || n, 'customer' || n || '@example.com' FROM s;
WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 1000) INSERT INTO products SELECT n, 'Product ' || n || ' & co', 'The <' || n || '> that a shop sells to ' || (n * 31) % 997 || ' homes', 100 + (n * 7919) % 90000, 1000000000 FROM s;
WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 10000) INSERT INTO orders SELECT n, 1 + (n * 7919) % 1000, CASE n % 3 WHEN 0 THEN 'paid' WHEN 1 THEN 'sent' ELSE 'open' END FROM s;
WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 50000) INSERT INTO order_lines SELECT n, 1 + (n - 1) / 5, 1 + (n * 7919) % 1000, 1 + n % 4, 100 + (n * 7919) % 90000 FROM s;
