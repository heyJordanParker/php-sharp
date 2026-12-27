<?php

class SharpPDO
{
    private $sharpHeld = null;

    public function __construct(
        string $dsn,
        ?string $username = null,
        #[\SensitiveParameter] ?string $password = null,
        ?array $options = null,
    ) {
        $this->sharpHeld = new \PDO($dsn, $username, $password, $options);
    }

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            throw new \Error(get_class($this) . ' object is uninitialized');
        }

        return $this->sharpHeld;
    }

    public function beginTransaction(): bool
    {
        return $this->sharpHeld()->beginTransaction();
    }

    public function commit(): bool
    {
        return $this->sharpHeld()->commit();
    }

    public function errorCode(): ?string
    {
        return $this->sharpHeld()->errorCode();
    }

    public function errorInfo(): array
    {
        return $this->sharpHeld()->errorInfo();
    }

    public function exec(string $statement): int|false
    {
        return $this->sharpHeld()->exec($statement);
    }

    public function getAttribute(int $attribute): mixed
    {
        return $this->sharpHeld()->getAttribute($attribute);
    }

    public function inTransaction(): bool
    {
        return $this->sharpHeld()->inTransaction();
    }

    public function lastInsertId(?string $name = null): string|false
    {
        return $this->sharpHeld()->lastInsertId($name);
    }

    public function prepare(string $query, array $options = []): \PDOStatement|false
    {
        return $this->sharpHeld()->prepare($query, $options);
    }

    public function query(string $query, ?int $fetchMode = null, mixed ...$fetchModeArgs): \PDOStatement|false
    {
        return $this->sharpHeld()->query($query, $fetchMode, ...$fetchModeArgs);
    }

    public function quote(string $string, int $type = 2): string|false
    {
        return $this->sharpHeld()->quote($string, $type);
    }

    public function rollBack(): bool
    {
        return $this->sharpHeld()->rollBack();
    }

    public function setAttribute(int $attribute, mixed $value): bool
    {
        return $this->sharpHeld()->setAttribute($attribute, $value);
    }
}

class SharpPDOStatement implements IteratorAggregate
{
    private $sharpHeld = null;

    public string $queryString;

    public function bindValue(string|int $param, mixed $value, int $type = 2): bool
    {
        return $this->sharpHeld->bindValue($param, $value, $type);
    }

    public function closeCursor(): bool
    {
        return $this->sharpHeld->closeCursor();
    }

    public function columnCount(): int
    {
        return $this->sharpHeld->columnCount();
    }

    public function errorCode(): ?string
    {
        return $this->sharpHeld->errorCode();
    }

    public function errorInfo(): array
    {
        return $this->sharpHeld->errorInfo();
    }

    public function execute(?array $params = null): bool
    {
        return $this->sharpHeld->execute($params);
    }

    public function fetch(int $mode = 0, int $cursorOrientation = 0, int $cursorOffset = 0): mixed
    {
        return $this->sharpHeld->fetch($mode, $cursorOrientation, $cursorOffset);
    }

    public function fetchAll(int $mode = 0, mixed ...$args): array
    {
        return $this->sharpHeld->fetchAll($mode, ...$args);
    }

    public function fetchColumn(int $column = 0): mixed
    {
        return $this->sharpHeld->fetchColumn($column);
    }

    public function fetchObject(?string $class = 'stdClass', array $constructorArgs = []): object|false
    {
        return $this->sharpHeld->fetchObject($class, $constructorArgs);
    }

    public function getColumnMeta(int $column): array|false
    {
        return $this->sharpHeld->getColumnMeta($column);
    }

    public function getIterator(): \Iterator
    {
        return $this->sharpHeld->getIterator();
    }

    public function rowCount(): int
    {
        return $this->sharpHeld->rowCount();
    }

    public function setFetchMode(int $mode, mixed ...$args)
    {
        return $this->sharpHeld->setFetchMode($mode, ...$args);
    }
}
