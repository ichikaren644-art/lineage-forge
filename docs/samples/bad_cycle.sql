-- Toggle this file to demonstrate Tarjan SCC cycle detection.
-- It creates a circular dependency: bad_a -> bad_b -> bad_c -> bad_a
CREATE VIEW bad_a AS
SELECT * FROM bad_c;

CREATE VIEW bad_b AS
SELECT * FROM bad_a;

CREATE VIEW bad_c AS
SELECT * FROM bad_b;
