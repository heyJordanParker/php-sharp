<?php

namespace Acme\Events;

use Psr\EventDispatcher\EventDispatcherInterface;
use Psr\EventDispatcher\ListenerProviderInterface;

// A plain PHP library's dispatcher, which follows PSR-14 and knows nothing of PHP#.
final class EventDispatcher implements EventDispatcherInterface
{
    public function __construct(private ListenerProviderInterface $provider)
    {
    }

    public function dispatch(object $event): object
    {
        foreach ($this->provider->getListenersForEvent($event) as $listener) {
            if (!is_callable($listener)) {
                throw new \LogicException('The listener provider gave a listener that is not callable.');
            }
            $listener($event);
        }

        return $event;
    }
}
