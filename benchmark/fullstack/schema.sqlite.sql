CREATE TABLE world (id integer PRIMARY KEY, random_number int NOT NULL);
WITH RECURSIVE g(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM g WHERE g < 10000)
INSERT INTO world SELECT g, 1 + (g * 7919) % 10000 FROM g;
CREATE TABLE customers (id integer PRIMARY KEY, name text NOT NULL, email text NOT NULL);
WITH RECURSIVE g(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM g WHERE g < 1000)
INSERT INTO customers SELECT g, 'Customer ' || g, 'customer' || g || '@example.com' FROM g;
CREATE TABLE products (id integer PRIMARY KEY, name text NOT NULL, description text NOT NULL, price_cents int NOT NULL, stock int NOT NULL);
WITH RECURSIVE g(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM g WHERE g < 1000)
INSERT INTO products SELECT g, 'Product ' || g || CASE WHEN g % 7 = 0 THEN ' & <Co>' ELSE '' END,
  'A "fine" product, number ' || g || ', for the home & office.', 100 + (g * 37) % 9900, 1000000000 FROM g;
CREATE TABLE orders (id integer PRIMARY KEY, customer_id int NOT NULL REFERENCES customers (id), total_cents int NOT NULL, status text NOT NULL);
WITH RECURSIVE g(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM g WHERE g < 10000)
INSERT INTO orders (customer_id, total_cents, status) SELECT 1 + g % 1000, 5000 + g, 'paid' FROM g;
CREATE TABLE order_lines (id integer PRIMARY KEY, order_id int NOT NULL REFERENCES orders (id), product_id int NOT NULL REFERENCES products (id), quantity int NOT NULL, price_cents int NOT NULL);
WITH RECURSIVE o(o) AS (SELECT 1 UNION ALL SELECT o + 1 FROM o WHERE o < 10000), l(l) AS (SELECT 1 UNION ALL SELECT l + 1 FROM l WHERE l < 4)
INSERT INTO order_lines (order_id, product_id, quantity, price_cents) SELECT o, 1 + (o * 13 + l * 101) % 1000, l, 100 * l FROM o, l ORDER BY o, l;
CREATE INDEX order_lines_order ON order_lines (order_id);
CREATE INDEX orders_customer ON orders (customer_id);
ANALYZE;
