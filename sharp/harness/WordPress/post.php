<?php

class WP_Post
{
    public function __construct(public string $post_title = '')
    {
    }
}

function add_action(string $hook, Closure $callback): bool
{
    return true;
}

function get_post(int $id): ?WP_Post
{
    return null;
}
