// SPDX-License-Identifier: GPL-3.0-only
// libcamera for CameraCtrl, behind the small C interface in ccam.h.

#include "ccam.h"
#include "ccam_bounds.h"

#include <algorithm>
#include <array>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <span>
#include <sstream>
#include <string>
#include <vector>

#include <linux/dma-buf.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#include <libcamera/libcamera.h>
#include <libcamera/logging.h>

using namespace libcamera;

namespace {

std::mutex g_lock;
// Never destroyed: tearing libcamera down while the process exits can hang.
CameraManager *g_cm = nullptr;

CameraManager *manager()
{
	std::lock_guard<std::mutex> l(g_lock);
	if (!g_cm) {
		// Only problems on stderr, unless LIBCAMERA_LOG_LEVELS asks for more.
		setenv("LIBCAMERA_LOG_LEVELS", "*:ERROR", 0);
		auto *cm = new CameraManager();
		if (cm->start()) {
			delete cm;
			return nullptr;
		}
		g_cm = cm;
	}
	return g_cm;
}

void esc(std::ostringstream &o, const std::string &s)
{
	o << '"';
	for (char c : s) {
		if (c == '"' || c == '\\')
			o << '\\' << c;
		else if ((unsigned char)c < 0x20)
			o << ' ';
		else
			o << c;
	}
	o << '"';
}

double num(const ControlValue &v)
{
	if (v.isNone() || v.isArray())
		return 0;
	switch (v.type()) {
	case ControlTypeBool:
		return v.get<bool>() ? 1 : 0;
	case ControlTypeByte:
		return v.get<uint8_t>();
	case ControlTypeInteger32:
		return v.get<int32_t>();
	case ControlTypeInteger64:
		return (double)v.get<int64_t>();
	case ControlTypeFloat:
		return v.get<float>();
	default:
		return 0;
	}
}

void sizes(std::ostringstream &o, const std::vector<Size> &list)
{
	o << '[';
	bool first = true;
	for (const Size &s : list) {
		if (!first)
			o << ',';
		first = false;
		o << '[' << s.width << ',' << s.height << ']';
	}
	o << ']';
}

/* Every size a format offers: its list, or for a range its ends. */
std::vector<Size> formatSizes(const StreamFormats &f, const PixelFormat &pf)
{
	std::vector<Size> v = f.sizes(pf);
	SizeRange r = f.range(pf);
	// The list has the usual sizes within the range; the largest the camera does is its end.
	if (r.max.width && std::find(v.begin(), v.end(), r.max) == v.end())
		v.push_back(r.max);
	if (v.size() == 1 && r.min.width && r.min != r.max)
		v.insert(v.begin(), r.min);
	return v;
}

struct Mapping {
	uint8_t *base = nullptr;
	size_t len = 0;
	int fd = -1;
};

void dmaSync(int fd, bool start)
{
	struct dma_buf_sync s = {};
	s.flags = (start ? DMA_BUF_SYNC_START : DMA_BUF_SYNC_END) | DMA_BUF_SYNC_READ;
	ioctl(fd, DMA_BUF_IOCTL_SYNC, &s);
}

void fill(ControlList &cl, const ccam_controls *c)
{
	if (!c)
		return;
	if (c->set & CCAM_SET_AE) {
		int32_t mode = c->ae ? controls::ExposureTimeModeAuto : controls::ExposureTimeModeManual;
		cl.set(controls::ExposureTimeMode, mode);
		cl.set(controls::AnalogueGainMode, c->ae ? controls::AnalogueGainModeAuto : controls::AnalogueGainModeManual);
		cl.set(controls::AeEnable, c->ae != 0);
	}
	if (c->set & CCAM_SET_EXPOSURE)
		cl.set(controls::ExposureTime, c->exposure_us);
	if (c->set & CCAM_SET_GAIN)
		cl.set(controls::AnalogueGain, c->gain);
	if (c->set & CCAM_SET_EV)
		cl.set(controls::ExposureValue, c->ev);
	if (c->set & CCAM_SET_AWB)
		cl.set(controls::AwbEnable, c->awb != 0);
	if (c->set & CCAM_SET_GAINS)
		cl.set(controls::ColourGains, { c->colour_gains[0], c->colour_gains[1] });
	if (c->set & CCAM_SET_AF_MODE)
		cl.set(controls::AfMode, c->af_mode);
	if (c->set & CCAM_SET_LENS)
		cl.set(controls::LensPosition, c->lens);
	if (c->set & CCAM_SET_AF_TRIGGER)
		cl.set(controls::AfTrigger, c->af_trigger);
	if (c->set & CCAM_SET_DURATION)
		cl.set(controls::FrameDurationLimits, { c->frame_duration_us[0], c->frame_duration_us[1] });
}

} // namespace

struct ccam_session {
	std::shared_ptr<Camera> cam;
	std::unique_ptr<CameraConfiguration> cfg;
	std::unique_ptr<FrameBufferAllocator> alloc;
	std::vector<std::unique_ptr<Request>> requests;
	Stream *main = nullptr;
	Stream *raw = nullptr;
	std::map<const FrameBuffer *, std::vector<Mapping>> maps;
	ccam_frame_cb cb = nullptr;
	void *user = nullptr;
	std::mutex lock;
	ControlList pending{ controls::controls };
	bool running = false;

	void done(Request *req);
	bool image(Request *req, Stream *s, ccam_image &out, std::vector<int> &synced);
};

bool ccam_session::image(Request *req, Stream *s, ccam_image &out, std::vector<int> &synced)
{
	if (!s)
		return false;
	auto it = req->buffers().find(s);
	if (it == req->buffers().end())
		return false;
	const FrameBuffer *fb = it->second;
	if (fb->metadata().status != FrameMetadata::FrameSuccess)
		return false;
	auto m = maps.find(fb);
	if (m == maps.end() || m->second.empty())
		return false;
	if (fb->planes().empty() || fb->metadata().planes().empty())
		return false;
	const FrameBuffer::Plane &p = fb->planes()[0];
	Mapping &mp = m->second[0];
	// What the driver says it filled is never trusted beyond the plane it filled, and the plane
	// never beyond its mapping (ccam_bounds.h; a faulty driver could report more, and the reader
	// would run past the mapping).
	size_t len = ccam_frame_len(p.offset, p.length, mp.len, fb->metadata().planes()[0].bytesused);
	if (!len)
		return false;
	dmaSync(mp.fd, true);
	synced.push_back(mp.fd);
	const StreamConfiguration &sc = s->configuration();
	out.data = mp.base + p.offset;
	out.len = len;
	out.width = sc.size.width;
	out.height = sc.size.height;
	out.stride = sc.stride;
	out.fourcc = sc.pixelFormat.fourcc();
	out.packed = sc.pixelFormat.modifier() != 0;
	return true;
}

void ccam_session::done(Request *req)
{
	if (req->status() == Request::RequestCancelled)
		return;
	ccam_image mainImg = {}, rawImg = {};
	ccam_meta meta = {};
	std::vector<int> synced;
	bool haveMain = image(req, main, mainImg, synced);
	bool haveRaw = image(req, raw, rawImg, synced);
	const ControlList &md = req->metadata();
	if (auto v = md.get(controls::SensorTimestamp))
		meta.timestamp_ns = *v;
	if (auto v = md.get(controls::ExposureTime)) {
		meta.exposure_us = *v;
		meta.have |= CCAM_HAVE_EXPOSURE;
	}
	if (auto v = md.get(controls::AnalogueGain)) {
		meta.gain = *v;
		meta.have |= CCAM_HAVE_GAIN;
	}
	if (auto v = md.get(controls::DigitalGain))
		meta.gain *= (meta.have & CCAM_HAVE_GAIN) ? *v : 1.0f;
	if (auto v = md.get(controls::LensPosition)) {
		meta.lens = *v;
		meta.have |= CCAM_HAVE_LENS;
	}
	if (auto v = md.get(controls::AfState)) {
		meta.af_state = *v;
		meta.have |= CCAM_HAVE_AF_STATE;
	}
	if (auto v = md.get(controls::ColourTemperature)) {
		meta.colour_temp = *v;
		meta.have |= CCAM_HAVE_CT;
	}
	if (auto v = md.get(controls::ColourGains)) {
		meta.colour_gains[0] = (*v)[0];
		meta.colour_gains[1] = (*v)[1];
		meta.have |= CCAM_HAVE_GAINS;
	}
	if (auto v = md.get(controls::ColourCorrectionMatrix)) {
		for (int i = 0; i < 9; i++)
			meta.ccm[i] = (*v)[i];
		meta.have |= CCAM_HAVE_CCM;
	}
	if (auto v = md.get(controls::FrameDuration)) {
		meta.frame_duration_us = *v;
		meta.have |= CCAM_HAVE_DURATION;
	}
	if (auto v = md.get(controls::Lux)) {
		meta.lux = *v;
		meta.have |= CCAM_HAVE_LUX;
	}
	if (auto v = md.get(controls::SensorBlackLevels)) {
		for (int i = 0; i < 4; i++)
			meta.black_levels[i] = (*v)[i];
		meta.have |= CCAM_HAVE_BLACK;
	}
	if (haveMain || haveRaw) {
		meta.sequence = req->sequence();
		cb(user, haveMain ? &mainImg : nullptr, haveRaw ? &rawImg : nullptr, &meta);
	}
	for (int fd : synced)
		dmaSync(fd, false);

	std::lock_guard<std::mutex> l(lock);
	if (!running)
		return;
	req->reuse(Request::ReuseBuffers);
	if (!pending.empty()) {
		req->controls().merge(pending, ControlList::MergePolicy::OverwriteExisting);
		pending.clear();
	}
	cam->queueRequest(req);
}

extern "C" char *ccam_info_json(void)
{
	CameraManager *cm = manager();
	if (!cm)
		return nullptr;
	std::ostringstream o;
	o << '[';
	bool firstCam = true;
	for (const std::shared_ptr<Camera> &cam : cm->cameras()) {
		if (!firstCam)
			o << ',';
		firstCam = false;
		const ControlList &p = cam->properties();
		o << "{\"id\":";
		esc(o, cam->id());
		o << ",\"model\":";
		esc(o, std::string(p.get(properties::Model).value_or("")));
		o << ",\"location\":" << p.get(properties::Location).value_or(-1);
		o << ",\"rotation\":" << p.get(properties::Rotation).value_or(0);
		o << ",\"cfa\":" << p.get(properties::draft::ColorFilterArrangement).value_or(-1);
		Size pa;
		if (auto a = p.get(properties::PixelArrayActiveAreas); a && !a->empty())
			pa = (*a)[0].size();
		else if (auto r = p.get(properties::PixelArrayArea))
			pa = r->size();
		o << ",\"pixel_array\":[" << pa.width << ',' << pa.height << ']';
		Size cell = p.get(properties::UnitCellSize).value_or(Size());
		o << ",\"unit_cell_nm\":[" << cell.width << ',' << cell.height << ']';
		o << ",\"pipeline\":";
		esc(o, std::string(p.get(properties::PipelineHandler).value_or("")));

		// Processed sizes (viewfinder role) and what the still role defaults to.
		o << ",\"processed\":{";
		if (auto c = cam->generateConfiguration({ StreamRole::Viewfinder }); c && !c->empty()) {
			const StreamFormats &f = c->at(0).formats();
			bool first = true;
			for (const PixelFormat &pf : f.pixelformats()) {
				if (!first)
					o << ',';
				first = false;
				esc(o, pf.toString());
				o << ':';
				sizes(o, formatSizes(f, pf));
			}
		}
		o << '}';
		Size still;
		if (auto c = cam->generateConfiguration({ StreamRole::StillCapture }); c && !c->empty()) {
			const StreamFormats &f = c->at(0).formats();
			for (const PixelFormat &pf : f.pixelformats())
				for (const Size &s : formatSizes(f, pf))
					if ((uint64_t)s.width * s.height > (uint64_t)still.width * still.height)
						still = s;
		}
		o << ",\"still\":[" << still.width << ',' << still.height << ']';
		o << ",\"raw\":{";
		if (auto c = cam->generateConfiguration({ StreamRole::Raw }); c && !c->empty()) {
			const StreamFormats &f = c->at(0).formats();
			bool first = true;
			for (const PixelFormat &pf : f.pixelformats()) {
				if (!first)
					o << ',';
				first = false;
				esc(o, pf.toString());
				o << ':';
				sizes(o, formatSizes(f, pf));
			}
		}
		o << '}';
		o << ",\"controls\":{";
		bool firstCtrl = true;
		for (const auto &[id, info] : cam->controls()) {
			if (!firstCtrl)
				o << ',';
			firstCtrl = false;
			esc(o, id->name());
			o << ":[" << num(info.min()) << ',' << num(info.max()) << ',' << num(info.def()) << ']';
		}
		o << "}}";
	}
	o << ']';
	std::string s = o.str();
	char *out = (char *)malloc(s.size() + 1);
	if (out)
		memcpy(out, s.c_str(), s.size() + 1);
	return out;
}

extern "C" void ccam_free(char *s)
{
	free(s);
}

static void setErr(char *err, size_t len, const std::string &m)
{
	if (err && len)
		snprintf(err, len, "%s", m.c_str());
}

extern "C" struct ccam_session *ccam_open(const char *id, uint32_t width, uint32_t height, int with_raw,
					 const struct ccam_controls *initial, ccam_frame_cb cb, void *user,
					 int *orientation, char *err, size_t errlen)
{
	CameraManager *cm = manager();
	if (!cm) {
		setErr(err, errlen, "libcamera didn't start");
		return nullptr;
	}
	auto s = std::make_unique<ccam_session>();
	s->cam = cm->get(id);
	if (!s->cam) {
		setErr(err, errlen, "no such camera");
		return nullptr;
	}
	if (s->cam->acquire()) {
		setErr(err, errlen, "busy");
		return nullptr;
	}
	std::vector<StreamRole> roles = { StreamRole::Viewfinder };
	if (with_raw)
		roles.push_back(StreamRole::Raw);
	s->cfg = s->cam->generateConfiguration(roles);
	if (!s->cfg || s->cfg->size() != roles.size()) {
		s->cam->release();
		setErr(err, errlen, "config");
		return nullptr;
	}
	StreamConfiguration &mc = s->cfg->at(0);
	mc.pixelFormat = formats::XBGR8888;
	if (width && height)
		mc.size = Size(width, height);
	mc.bufferCount = std::max(mc.bufferCount, 4u);
	if (with_raw) {
		StreamConfiguration &rc = s->cfg->at(1);
		const StreamFormats &f = rc.formats();
		Size best;
		for (const PixelFormat &pf : f.pixelformats())
			for (const Size &sz : formatSizes(f, pf))
				if ((uint64_t)sz.width * sz.height > (uint64_t)best.width * best.height) {
					best = sz;
					rc.pixelFormat = pf;
				}
		if (best.width)
			rc.size = best;
		rc.bufferCount = mc.bufferCount;
	}
	if (s->cfg->validate() == CameraConfiguration::Invalid || s->cam->configure(s->cfg.get())) {
		s->cam->release();
		setErr(err, errlen, "config");
		return nullptr;
	}
	if (orientation)
		*orientation = (int)s->cfg->orientation;
	s->main = mc.stream();
	if (with_raw)
		s->raw = s->cfg->at(1).stream();
	s->alloc = std::make_unique<FrameBufferAllocator>(s->cam);
	for (StreamConfiguration &sc : *s->cfg) {
		if (s->alloc->allocate(sc.stream()) < 0) {
			s->alloc.reset();
			s->cam->release();
			setErr(err, errlen, "buffers");
			return nullptr;
		}
		for (const std::unique_ptr<FrameBuffer> &fb : s->alloc->buffers(sc.stream())) {
			std::vector<Mapping> planes;
			const FrameBuffer::Plane &p0 = fb->planes()[0];
			size_t len = 0;
			for (const FrameBuffer::Plane &p : fb->planes())
				if (p.fd.get() == p0.fd.get())
					len = std::max(len, (size_t)(p.offset + p.length));
			Mapping m;
			m.fd = p0.fd.get();
			m.len = len;
			void *addr = mmap(nullptr, len, PROT_READ, MAP_SHARED, m.fd, 0);
			if (addr == MAP_FAILED) {
				setErr(err, errlen, "mmap");
				s->alloc.reset();
				s->cam->release();
				return nullptr;
			}
			m.base = (uint8_t *)addr;
			planes.push_back(m);
			s->maps[fb.get()] = planes;
		}
	}
	// One request per buffer of the main stream, each with a RAW buffer when there is one.
	const auto &mainBufs = s->alloc->buffers(s->main);
	for (size_t i = 0; i < mainBufs.size(); i++) {
		std::unique_ptr<Request> r = s->cam->createRequest(i);
		if (!r || r->addBuffer(s->main, mainBufs[i].get()))
			break;
		if (s->raw) {
			const auto &rawBufs = s->alloc->buffers(s->raw);
			if (i >= rawBufs.size() || r->addBuffer(s->raw, rawBufs[i].get()))
				break;
		}
		s->requests.push_back(std::move(r));
	}
	if (s->requests.empty()) {
		setErr(err, errlen, "requests");
		ccam_close(s.release());
		return nullptr;
	}
	s->cb = cb;
	s->user = user;
	s->cam->requestCompleted.connect(s.get(), &ccam_session::done);
	ControlList start{ controls::controls };
	fill(start, initial);
	if (s->cam->start(&start)) {
		setErr(err, errlen, "start");
		s->cam->requestCompleted.disconnect(s.get());
		ccam_close(s.release());
		return nullptr;
	}
	{
		std::lock_guard<std::mutex> l(s->lock);
		s->running = true;
		for (std::unique_ptr<Request> &r : s->requests) {
			fill(r->controls(), initial);
			s->cam->queueRequest(r.get());
		}
	}
	return s.release();
}

extern "C" void ccam_set(struct ccam_session *s, const struct ccam_controls *c)
{
	if (!s)
		return;
	std::lock_guard<std::mutex> l(s->lock);
	fill(s->pending, c);
}

extern "C" void ccam_close(struct ccam_session *s)
{
	if (!s)
		return;
	{
		std::lock_guard<std::mutex> l(s->lock);
		s->running = false;
	}
	s->cam->stop();
	s->cam->requestCompleted.disconnect(s);
	s->requests.clear();
	for (auto &[fb, planes] : s->maps)
		for (Mapping &m : planes)
			if (m.base)
				munmap(m.base, m.len);
	s->maps.clear();
	s->alloc.reset();
	s->cam->release();
	s->cam.reset();
	delete s;
}
