/* SPDX-License-Identifier: GPL-3.0-only */
/* A small C interface to libcamera for CameraCtrl: list the cameras, open one with a processed
 * stream (and optionally the sensor's RAW stream), get every frame with its metadata, set
 * controls, close. Frames are only lent to the callback: it copies what it needs and returns. */
#ifndef CCAM_H
#define CCAM_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

struct ccam_image {
	const uint8_t *data;
	size_t len;
	uint32_t width, height, stride;
	/* DRM fourcc of the pixel format. */
	uint32_t fourcc;
	/* 1 when the samples are MIPI CSI-2 packed (the fourcc's modifier). */
	uint32_t packed;
};

enum {
	CCAM_HAVE_EXPOSURE = 1 << 0,
	CCAM_HAVE_GAIN = 1 << 1,
	CCAM_HAVE_LENS = 1 << 2,
	CCAM_HAVE_AF_STATE = 1 << 3,
	CCAM_HAVE_CT = 1 << 4,
	CCAM_HAVE_GAINS = 1 << 5,
	CCAM_HAVE_CCM = 1 << 6,
	CCAM_HAVE_DURATION = 1 << 7,
	CCAM_HAVE_LUX = 1 << 8,
	CCAM_HAVE_BLACK = 1 << 9,
};

struct ccam_meta {
	uint32_t have;
	uint32_t sequence;
	int64_t timestamp_ns;
	int32_t exposure_us;
	float gain;
	float lens;
	int32_t af_state;
	int32_t colour_temp;
	float colour_gains[2];
	float ccm[9];
	int64_t frame_duration_us;
	float lux;
	int32_t black_levels[4];
};

/* main is the processed stream, raw is NULL unless the session has a RAW stream. */
typedef void (*ccam_frame_cb)(void *user, const struct ccam_image *main, const struct ccam_image *raw, const struct ccam_meta *meta);

enum {
	CCAM_SET_AE = 1 << 0,          /* ae: 1 auto exposure and gain, 0 manual */
	CCAM_SET_EXPOSURE = 1 << 1,    /* exposure_us */
	CCAM_SET_GAIN = 1 << 2,        /* gain */
	CCAM_SET_EV = 1 << 3,          /* ev */
	CCAM_SET_AWB = 1 << 4,         /* awb: 1 auto, 0 manual with colour_gains */
	CCAM_SET_GAINS = 1 << 5,       /* colour_gains */
	CCAM_SET_AF_MODE = 1 << 6,     /* af_mode: 0 manual, 1 auto, 2 continuous */
	CCAM_SET_LENS = 1 << 7,        /* lens */
	CCAM_SET_AF_TRIGGER = 1 << 8,  /* af_trigger: 0 start, 1 cancel */
	CCAM_SET_DURATION = 1 << 9,    /* frame_duration_us[2] */
};

struct ccam_controls {
	uint32_t set;
	int32_t ae;
	int32_t exposure_us;
	float gain;
	float ev;
	int32_t awb;
	float colour_gains[2];
	int32_t af_mode;
	float lens;
	int32_t af_trigger;
	int64_t frame_duration_us[2];
};

/* Every camera as JSON (an array); free with ccam_free. NULL when libcamera can't start. */
char *ccam_info_json(void);
void ccam_free(char *s);

struct ccam_session;
/* Opens [id] with a processed stream of [width]x[height] (0x0: the camera's default) and,
 * when [with_raw], the RAW stream at its largest size. [initial] (may be NULL) is applied from
 * the first frame. On failure returns NULL with a message in [err]. [orientation] receives the
 * EXIF orientation (1..8) of the frames as produced. */
struct ccam_session *ccam_open(const char *id, uint32_t width, uint32_t height, int with_raw,
			       const struct ccam_controls *initial, ccam_frame_cb cb, void *user,
			       int *orientation, char *err, size_t errlen);
/* Controls for the next frames. */
void ccam_set(struct ccam_session *s, const struct ccam_controls *c);
/* Stops, frees and releases the camera; no callback runs after it returns. */
void ccam_close(struct ccam_session *s);

#ifdef __cplusplus
}
#endif
#endif
