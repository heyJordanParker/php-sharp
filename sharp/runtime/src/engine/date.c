/* What ext/date/php_date.c asks of timelib, for src/date.rs. */

#include <string.h>

#include "timelib.h"
#include "timelib_private.h"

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

/* What sharp_date_parse tells of a text, in the order php_date_do_return_parsed_time writes it. A field with no name is
 * keyed by its number. */
enum { PARSED_BOOL, PARSED_INT, PARSED_FLOAT, PARSED_TEXT, PARSED_OPEN, PARSED_CLOSE };

typedef void (*parsed_field)(void *into, const char *name, int kind, long long number, double real, const char *text);

static void parsed_int(parsed_field field, void *into, const char *name, long long number)
{
	field(into, name, PARSED_INT, number, 0, NULL);
}

static void parsed_bool(parsed_field field, void *into, const char *name, int truth)
{
	field(into, name, PARSED_BOOL, truth, 0, NULL);
}

static void parsed_text(parsed_field field, void *into, const char *name, const char *text)
{
	field(into, name, PARSED_TEXT, 0, 0, text);
}

static void parsed_set(parsed_field field, void *into, const char *name, long long number)
{
	if (number == TIMELIB_UNSET) {
		parsed_bool(field, into, name, 0);
	} else {
		parsed_int(field, into, name, number);
	}
}

static void parsed_messages(parsed_field field, void *into, const char *count_name, const char *name, int count,
	const timelib_error_message *messages)
{
	parsed_int(field, into, count_name, count);
	field(into, name, PARSED_OPEN, 0, 0, NULL);
	for (int i = 0; i < count; i++) {
		field(into, NULL, PARSED_TEXT, messages[i].position, 0, messages[i].message);
	}
	field(into, NULL, PARSED_CLOSE, 0, 0, NULL);
}

/* date_parse, or date_parse_from_format where there is a format. */
void sharp_date_parse(const char *format, const char *text, size_t length, void *into, parsed_field field)
{
	timelib_error_container *errors;
	timelib_time *time = format
		? timelib_parse_from_format(format, text, length, &errors, timelib_builtin_db(), zone_read)
		: timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);

	parsed_set(field, into, "year", time->y);
	parsed_set(field, into, "month", time->m);
	parsed_set(field, into, "day", time->d);
	parsed_set(field, into, "hour", time->h);
	parsed_set(field, into, "minute", time->i);
	parsed_set(field, into, "second", time->s);
	if (time->us == TIMELIB_UNSET) {
		parsed_bool(field, into, "fraction", 0);
	} else {
		field(into, "fraction", PARSED_FLOAT, 0, (double)time->us / 1000000.0, NULL);
	}
	parsed_messages(field, into, "warning_count", "warnings", errors->warning_count, errors->warning_messages);
	parsed_messages(field, into, "error_count", "errors", errors->error_count, errors->error_messages);
	timelib_error_container_dtor(errors);

	parsed_bool(field, into, "is_localtime", time->is_localtime);
	if (time->is_localtime) {
		parsed_set(field, into, "zone_type", time->zone_type);
		switch (time->zone_type) {
			case TIMELIB_ZONETYPE_OFFSET:
				parsed_set(field, into, "zone", time->z);
				parsed_bool(field, into, "is_dst", time->dst);
				break;
			case TIMELIB_ZONETYPE_ID:
				if (time->tz_abbr) {
					parsed_text(field, into, "tz_abbr", time->tz_abbr);
				}
				if (time->tz_info) {
					parsed_text(field, into, "tz_id", time->tz_info->name);
				}
				break;
			case TIMELIB_ZONETYPE_ABBR:
				parsed_set(field, into, "zone", time->z);
				parsed_bool(field, into, "is_dst", time->dst);
				parsed_text(field, into, "tz_abbr", time->tz_abbr);
				break;
		}
	}
	if (time->have_relative) {
		field(into, "relative", PARSED_OPEN, 0, 0, NULL);
		parsed_int(field, into, "year", time->relative.y);
		parsed_int(field, into, "month", time->relative.m);
		parsed_int(field, into, "day", time->relative.d);
		parsed_int(field, into, "hour", time->relative.h);
		parsed_int(field, into, "minute", time->relative.i);
		parsed_int(field, into, "second", time->relative.s);
		if (time->relative.have_weekday_relative) {
			parsed_int(field, into, "weekday", time->relative.weekday);
		}
		if (time->relative.have_special_relative && (time->relative.special.type == TIMELIB_SPECIAL_WEEKDAY)) {
			parsed_int(field, into, "weekdays", time->relative.special.amount);
		}
		if (time->relative.first_last_day_of) {
			parsed_bool(field, into, time->relative.first_last_day_of == TIMELIB_SPECIAL_FIRST_DAY_OF_MONTH
				? "first_day_of_month" : "last_day_of_month", 1);
		}
		field(into, NULL, PARSED_CLOSE, 0, 0, NULL);
	}
	timelib_time_dtor(time);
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
