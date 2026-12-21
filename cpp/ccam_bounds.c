/* SPDX-License-Identifier: GPL-3.0-only */
/* ccam_frame_len as a symbol, for the unit tests. */
#include "ccam_bounds.h"

size_t ccam_frame_len_checked(uint64_t plane_offset, uint64_t plane_length, uint64_t map_len, uint64_t used)
{
	return ccam_frame_len(plane_offset, plane_length, map_len, used);
}
