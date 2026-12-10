<?php

/**
 * A collected series of stack traces and some utility methods to aggregate them.
 *
 * ExcimerLog acts as a container for ExcimerLogEntry objects. The Iterator or
 * ArrayAccess interfaces may be used to access them. For example:
 *
 *   foreach ($profiler->getLog() as $entry) {
 *      var_dump($entry->getTrace());
 *   }
 */
class ExcimerLog implements ArrayAccess, Iterator
{
    /**
     * ExcimerLog is not constructible by user code. Objects of this type
     * are available via:
     *   - ExcimerProfiler::getLog()
     *   - ExcimerProfiler::flush()
     *   - The callback to ExcimerProfiler::setFlushCallback()
     */
    final private function __construct() {}

    /**
     * Aggregate the stack traces and convert them to a line-based format
     * understood by Brendan Gregg's FlameGraph utility. Each stack trace is
     * represented as a series of function names, separated by semicolons.
     * After this identifier, there is a single space character, then a number
     * giving the number of times the stack appeared. Then there is a line
     * break. This is repeated for each unique stack trace.
     *
     * @return string
     */
    public function formatCollapsed() {}

    /**
     * Produce an array with an element for every function which appears in
     * the log. The key is a human-readable unique identifier for the function,
     * method or closure. The value is an associative array with the following
     * elements:
     *
     *   - self: The number of events in which the function itself was running,
     *     no other userspace function was being called. This includes time
     *     spent in internal functions that this function called.
     *   - inclusive: The number of events in which this function appeared
     *     somewhere in the stack.
     *
     * And optionally the following elements, if they are relevant:
     *
     *   - file: The filename in which the function appears
     *   - line: The exact line number at which the first relevant event
     *     occurred.
     *   - class: The class name in which the method is defined
     *   - function: The name of the function or method
     *   - closure_line: The line number at which the closure was defined
     *
     * The event counts in the "self" and "inclusive" fields are adjusted for
     * overruns. They represent an estimate of the number of profiling periods
     * in which those functions were present.
     *
     * @return array
     */
    public function aggregateByFunction() {}

    /**
     * Get an array which can be JSON encoded for import into speedscope
     *
     * @return array
     */
    public function getSpeedscopeData() {}

    /**
     * Get the total number of profiling periods represented by this log.
     *
     * @return int
     */
    public function getEventCount() {}

    /**
     * Get the current ExcimerLogEntry object. Part of the Iterator interface.
     *
     * @return ExcimerLogEntry|null
     */
    public function current() {}

    /**
     * Get the current integer key or null. Part of the Iterator interface.
     *
     * @return int|null
     */
    public function key() {}

    /**
     * Advance to the next log entry. Part of the Iterator interface.
     */
    public function next() {}

    /**
     * Rewind back to the first log entry. Part of the Iterator interface.
     */
    public function rewind() {}

    /**
     * Check if the current position is valid. Part of the Iterator interface.
     *
     * @return bool
     */
    public function valid() {}

    /**
     * Get the number of log entries contained in this log. This is always less
     * than or equal to the number returned by getEventCount(), which includes
     * overruns.
     *
     * @return int
     */
    public function count() {}

    /**
     * Determine whether a log entry exists at the specified array offset.
     * Part of the ArrayAccess interface.
     *
     * @param int $offset
     * @return bool
     */
    public function offsetExists($offset) {}

    /**
     * Get the ExcimerLogEntry object at the specified array offset.
     *
     * @param int $offset
     * @return ExcimerLogEntry|null
     */
    public function offsetGet($offset) {}

    /**
     * This function is included for compliance with the ArrayAccess interface.
     * It raises a warning and does nothing.
     *
     * @param int $offset
     * @param mixed $value
     */
    public function offsetSet($offset, $value) {}

    /**
     * This function is included for compliance with the ArrayAccess interface.
     * It raises a warning and does nothing.
     *
     * @param int $offset
     */
    public function offsetUnset($offset) {}
}

class ExcimerLogEntry
{
    /**
     * ExcimerLogEntry is not constructible by user code.
     */
    final private function __construct() {}

    /**
     * Get the time at which the event occurred. This is the floating point
     * number of seconds since the ExcimerProfiler object was constructed.
     *
     * @return float
     */
    public function getTimestamp() {}

    /**
     * Get the event count represented by this log entry. This will typically
     * be 1. If there were overruns, it will be 1 plus the number of overruns.
     *
     * @return int
     */
    public function getEventCount() {}

    /**
     * Get an array of associative arrays describing the stack trace at the time
     * of the event. The first element in the array is the function which was
     * executing, the second function is the caller (parent) of that function,
     * and so on. Each element is an associative array with the following
     * optional fields:
     *
     *   - file: The filename in which the function appears
     *   - line: The exact line number at which the event occurred.
     *   - class: The class name in which the method is defined
     *   - function: The name of the function or method
     *   - closure_line: The line number at which the closure was defined
     *
     * @return array
     */
    public function getTrace() {}
}

/**
 * A sampling profiler.
 *
 * Collects a stack trace every time a timer event fires.
 */
class ExcimerProfiler
{
    /**
     * Set the period.
     *
     * This will take effect the next time start() is called.
     *
     * If this method is not called, the default period of 0.1 seconds
     * will be used.
     *
     * @param float $period The period in seconds
     */
    public function setPeriod($period) {}

    /**
     * Set the event type. May be either EXCIMER_REAL, for real (wall-clock)
     * time, or EXCIMER_CPU, for CPU time. The default is EXCIMER_REAL.
     *
     * This will take effect the next time start() is called.
     *
     * @param int $eventType
     */
    public function setEventType($eventType) {}

    /**
     * Set the maximum depth of stack trace collection. If this depth is
     * exceeded, the traversal up the stack will be terminated, so the function
     * will appear to have no caller.
     *
     * By default, there is no limit. If this is called with a depth of zero,
     * the limit is disabled.
     *
     * This will take effect immediately.
     *
     * @param int $maxDepth
     */
    public function setMaxDepth($maxDepth) {}

    /**
     * Set a callback which will be called once the specified number of samples
     * has been collected.
     *
     * When the ExcimerProfiler object is destroyed, the callback will also
     * be called, unless no samples have been collected.
     *
     * The callback will be called with a single argument: the ExcimerLog
     * object containing the samples. Before the callback is called, a new
     * ExcimerLog object will be created and registered with the
     * ExcimerProfiler. So ExcimerProfiler::getLog() should not be used from
     * the callback, since it will not return the samples.
     *
     * @param callable $callback
     * @param int $maxSamples
     */
    public function setFlushCallback($callback, $maxSamples) {}

    /**
     * Clear the flush callback. No callback will be called regardless of
     * how many samples are collected.
     */
    public function clearFlushCallback() {}

    /**
     * Start the profiler. If the profiler was already running, it will be
     * stopped and restarted with new options.
     */
    public function start() {}

    /**
     * Stop the profiler.
     */
    public function stop() {}

    /**
     * Get the current ExcimerLog object.
     *
     * Note that if the profiler is running, the object thus returned may be
     * modified by a timer event at any time, potentially invalidating your
     * analysis. Instead, the profiler should be stopped first, or flush()
     * should be used.
     *
     * @return ExcimerLog
     */
    public function getLog() {}

    /**
     * Create and register a new ExcimerLog object, and return the old
     * ExcimerLog object.
     *
     * This will return all accumulated events to this point, and reset the
     * log with a new log of zero length.
     *
     * @return ExcimerLog
     */
    public function flush() {}
}

/**
 * Generic timer class. Calls a callback after a specified time has elapsed, or
 * periodically with a given interval.
 */
class ExcimerTimer
{
    /**
     * Set the type of time used by this object. May be either EXCIMER_REAL for
     * real (wall-clock) time, or EXCIMER_CPU for CPU time. If this function is
     * not called, EXCIMER_REAL will be used.
     *
     * @param int $eventType
     */
    public function setEventType($eventType) {}

    /**
     * Switch to one-shot mode, and set the interval. This will take effect
     * when start() is next called.
     *
     * @param float $interval The interval in seconds
     */
    public function setInterval($interval) {}

    /**
     * Switch to periodic mode, and set the period. This will take effect when
     * start() is next called.
     *
     * @param float $interval The period in seconds.
     */
    public function setPeriod($period) {}

    /**
     * Set the callback function, to be called next time either a one-shot
     * or periodic event occurs.
     *
     * The callback function shall take one parameter: an integer representing
     * the number of periods which have elapsed since the callback was last
     * called. This may be greater than 1 for two reasons:
     *
     *   - The kernel or C library may fail to respond to the event in time,
     *     and so may increment an overrun counter.
     *
     *   - The native callback may be called multiple times before the PHP VM
     *     has the chance to interrupt execution. For example, a long-running
     *     native function such as a database connect will not be interrupted
     *     when the timer is triggered.
     *
     * If the callback is set to null, or if this function has not been called,
     * no action is taken when the event occurs.
     *
     * @param callable|null $callback
     */
    public function setCallback($callback) {}

    /**
     * Start the timer.
     *
     * If the timer is already running, it will be stopped and restarted,
     * respecting any changes to the interval, period or event type.
     */
    public function start() {}

    /**
     * Stop the timer.
     *
     * If the timer is not already running, this will have no effect.
     */
    public function stop() {}

    /**
     * Get the time until the next expiration, in seconds. If this is zero,
     * the timer is currently not running.
     *
     * @return float
     */
    public function getTime() {}
}

/** Real (wall-clock) time */
const EXCIMER_REAL = 0;

/** CPU time (user and system) consumed by the thread during execution */
const EXCIMER_CPU = 1;

/**
 * Abbreviated interface for starting a wall-clock timer. Equivalent to:
 *
 *   $timer = new ExcimerTimer;
 *   $timer->setCallback($callback);
 *   $timer->setInterval($interval);
 *   $timer->start();
 *   return $timer;
 *
 * Note that you must keep a copy of the return value. If it goes out of scope,
 * the object will be destroyed and the timer will stop.
 *
 * If the callback is not callable, a warning is raised and null is returned.
 *
 * @param callable $callback
 * @param float $interval
 * @return ExcimerTimer|null
 */
function excimer_set_timeout($callback, $interval) {}
