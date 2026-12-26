# 120. A connection belongs to the process

A server answers many requests, and each new connection costs more time than most queries. A database borrows a connection from the process for one scope, and it comes back with nothing of that scope on it.

Rejected: a connection for each `Database` object, which opens one for each request. A pooler beside the database, which each app would have to run.
