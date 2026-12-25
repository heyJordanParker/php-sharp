/* What ext/date/php_date.c asks of timelib, for src/date.rs. */

#include <string.h>

#include "timelib.h"

typedef struct zone_held {
	char *name;
	timelib_tzinfo *zone;
	struct zone_held *next;
} zone_held;

/* php_date.c's tzcache: each zone a thread reads is read once. */
static __thread zone_held *zones;

static timelib_tzinfo *zone_read(const char *name, const timelib_tzdb *database, int *error)
{
	zone_held *held;

	for (held = zones; held; held = held->next) {
		if (strcmp(held->name, name) == 0) {
			return held->zone;
		}
	}

	timelib_tzinfo *zone = timelib_parse_tzfile(name, database, error);
	if (zone) {
		held = malloc(sizeof(zone_held));
		held->name = strdup(name);
		held->zone = zone;
		held->next = zones;
		zones = held;
	}

	return zone;
}

int sharp_date_zone_valid(const char *name)
{
	return timelib_timezone_id_is_valid(name, timelib_builtin_db());
}

timelib_tzinfo *sharp_date_zone(const char *name)
{
	int error;

	return zone_read(name, timelib_builtin_db(), &error);
}

/* The offset from UTC, whether summer time is on, and the abbreviation a zone has at a time. */
void sharp_date_offset(timelib_tzinfo *zone, long long timestamp, long long *offset, int *dst, char abbreviation[16])
{
	timelib_time_offset *found = timelib_get_time_zone_info(timestamp, zone);

	*offset = found->offset;
	*dst = found->is_dst;
	strncpy(abbreviation, found->abbr, 15);
	abbreviation[15] = 0;
	timelib_time_offset_dtor(found);
}

static timelib_time *local(timelib_tzinfo *zone, long long now)
{
	timelib_time *time = timelib_time_ctor();

	if (zone) {
		time->tz_info = zone;
		time->zone_type = TIMELIB_ZONETYPE_ID;
		timelib_unixtime2local(time, now);
	} else {
		timelib_unixtime2gmt(time, now);
	}

	return time;
}

/* strtotime: 1 with the time, 0 where the text is no time, -1 where it doesn't fit. */
int sharp_date_strtotime(const char *text, size_t length, long long now_at, timelib_tzinfo *zone, long long *out)
{
	timelib_error_container *errors;
	timelib_time *now = local(zone, now_at);
	timelib_time *time = timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);
	int failed = errors->error_count;
	int too_far = 0;

	timelib_error_container_dtor(errors);
	if (!failed) {
		timelib_fill_holes(time, now, TIMELIB_NO_CLONE);
		timelib_update_ts(time, zone);
		*out = timelib_date_to_int(time, &too_far);
	}
	timelib_time_dtor(now);
	timelib_time_dtor(time);

	return failed ? 0 : too_far ? -1 : 1;
}

/* php_mktime, over hour, minute, second, month, day and year, each given or not. No zone is UTC. */
int sharp_date_mktime(timelib_tzinfo *zone, long long now_at, const long long *fields, unsigned given, long long *out)
{
	timelib_time *now = local(zone, now_at);
	int too_far = 0;

	if (given & 1) now->h = fields[0];
	if (given & 2) now->i = fields[1];
	if (given & 4) now->s = fields[2];
	if (given & 8) now->m = fields[3];
	if (given & 16) now->d = fields[4];
	if (given & 32) {
		long long year = fields[5];

		if (year >= 0 && year < 70) {
			year += 2000;
		} else if (year >= 70 && year <= 100) {
			year += 1900;
		}
		now->y = year;
	}
	timelib_update_ts(now, zone);
	*out = timelib_date_to_int(now, &too_far);
	timelib_time_dtor(now);

	return !too_far;
}
