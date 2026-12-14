/* SPDX-License-Identifier: GPL-3.0-only */
/* Builds without libcamera (quick compile checks on a computer): no cameras. */
#include "ccam.h"
#include <stdio.h>
#include <stdlib.h>

char *ccam_info_json(void) { return NULL; }
void ccam_free(char *s) { free(s); }
struct ccam_session *ccam_open(const char *id, uint32_t width, uint32_t height, int with_raw,
			       const struct ccam_controls *initial, ccam_frame_cb cb, void *user,
			       int *orientation, char *err, size_t errlen)
{
	(void)id; (void)width; (void)height; (void)with_raw; (void)initial; (void)cb; (void)user; (void)orientation;
	if (err && errlen)
		snprintf(err, errlen, "built without libcamera");
	return NULL;
}
void ccam_set(struct ccam_session *s, const struct ccam_controls *c) { (void)s; (void)c; }
void ccam_close(struct ccam_session *s) { (void)s; }
