<?php

namespace App;

// What Order.query() gives, as Eloquent's builder does: cursor() reads rows one at a time. Order.query() gives it the
// row, since an example's own Order takes other constructor arguments than the harness's.
final class OrderQuery
{
    public function __construct(private Order $row) {}

    /** @return iterable<Order> */
    public function cursor(): iterable
    {
        yield $this->row;
    }
}
