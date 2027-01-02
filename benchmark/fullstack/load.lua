-- Loads one endpoint of the suite, named by the first argument, with ids each thread picks at random.
-- The last line of the output is the round's result as JSON.
local threads = 0

function setup(thread)
    thread:set("number", threads)
    threads = threads + 1
end

local function id(most)
    return math.random(1, most)
end

local ready = {}

local make = {
    json = function() return wrk.format("GET", "/json") end,
    product = function() return wrk.format("GET", "/products/" .. id(1000)) end,
    queries = function() return wrk.format("GET", "/queries?queries=20") end,
    updates = function() return wrk.format("POST", "/updates?queries=20") end,
    order = function() return wrk.format("GET", "/orders/" .. id(10000)) end,
    buy = function()
        local lines = {}
        for at = 1, 3 do
            lines[at] = string.format('{"productId":%d,"quantity":%d}', id(300) + 300 * (at - 1), at)
        end
        local body = string.format('{"customerId":%d,"lines":[%s]}', id(1000), table.concat(lines, ","))
        return wrk.format("POST", "/orders", { ["content-type"] = "application/json" }, body)
    end,
    catalog = function() return wrk.format("GET", "/catalog?after=" .. id(900)) end,
}

function init(args)
    math.randomseed(os.time() * 100 + number)
    for at = 1, 512 do
        ready[at] = make[args[1]]()
    end
end

-- With a pause, each connection waits that many milliseconds on average before each request, so every server answers
-- the same rate, as its own speed no longer sets it.
local pause = tonumber(os.getenv("PAUSE") or "0")
if pause > 0 then
    function delay()
        return math.floor(-math.log(1 - math.random()) * pause + 0.5)
    end
end

local at = 0

function request()
    at = at % 512 + 1
    return ready[at]
end

function done(summary, latency)
    local errors = summary.errors
    io.write(string.format(
        '{"requests":%d,"microseconds":%d,"p50":%d,"p99":%d,"p999":%d,"max":%d,"errors":%d,"timeouts":%d}\n',
        summary.requests, summary.duration, latency:percentile(50), latency:percentile(99), latency:percentile(99.9),
        latency.max, errors.connect + errors.read + errors.write + errors.status, errors.timeout))
end
