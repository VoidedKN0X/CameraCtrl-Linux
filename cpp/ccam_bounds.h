/* SPDX-License-Identifier: GPL-3.0-only */
/* How many bytes of a frame may be read: one rule, used by the libcamera bridge (ccam.cpp) and
 * checked by the unit tests (src/camera/ffi.rs) with the layouts real cameras report. */
#ifndef CCAM_BOUNDS_H
#define CCAM_BOUNDS_H

#include <stddef.h>
#include <stdint.h>

/* A frame's first plane lies at [plane_offset, plane_offset + plane_length) of a mapping of
 * map_len bytes; the driver says it filled `used` bytes of it. Returns the bytes to read from
 * the start of the plane, or 0 when the plane doesn't lie inside the mapping (nothing is read).
 * A driver that reports nothing (0), as some do for every frame, or more than the plane holds,
 * gets the whole plane: never less than the picture, never past the plane. */
static inline size_t ccam_frame_len(uint64_t plane_offset, uint64_t plane_length, uint64_t map_len, uint64_t used)
{
	if (plane_length == 0 || plane_offset > map_len || plane_length > map_len - plane_offset)
		return 0;
	return (size_t)((used && used <= plane_length) ? used : plane_length);
}

#endif
