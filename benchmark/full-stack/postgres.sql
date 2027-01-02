-- The rows, as PostgreSQL makes them. sqlite.sql makes the same ones.
INSERT INTO world SELECT n, 1 + (n * 7919) % 10000 FROM generate_series(1, 10000) n;
INSERT INTO customers SELECT n, 'Customer ' || n, 'customer' || n || '@example.com' FROM generate_series(1, 1000) n;
INSERT INTO products SELECT n, 'Product ' || n || ' & co', 'The <' || n || '> that a shop sells to ' || (n * 31) % 997 || ' homes', 100 + (n * 7919) % 90000, 1000000000 FROM generate_series(1, 1000) n;
INSERT INTO orders SELECT n, 1 + (n * 7919) % 1000, CASE n % 3 WHEN 0 THEN 'paid' WHEN 1 THEN 'sent' ELSE 'open' END FROM generate_series(1, 10000) n;
INSERT INTO order_lines SELECT n, 1 + (n - 1) / 5, 1 + (n * 7919) % 1000, 1 + n % 4, 100 + (n * 7919) % 90000 FROM generate_series(1, 50000) n;
CREATE SEQUENCE order_ids OWNED BY orders.id START 1000001;
ALTER TABLE orders ALTER COLUMN id SET DEFAULT nextval('order_ids');
CREATE SEQUENCE order_line_ids OWNED BY order_lines.id START 1000001;
ALTER TABLE order_lines ALTER COLUMN id SET DEFAULT nextval('order_line_ids');

-- A commit waits for no disk, in any of the apps, as the suite's SQLite file lies in memory: a disk that other programs
-- use too would be what the pages that write measure.
ALTER DATABASE suite SET synchronous_commit = off;
