// Standalone, local-only RGB16 worker. Build against the user's own SDK.
// No Nikon headers, libraries, profiles or sample code are part of NefKon.
#include <CoreServices/CoreServices.h>
#include <Nkfl_Interface.h>
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <map>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>
#include <array>
#include <unistd.h>
#include <poll.h>
#include <iostream>
#include <memory>

namespace {
using std::runtime_error;
using std::string;
using Code = unsigned long;
using Options = std::map<string, string>;

void require(bool ok, const string &why) {
    if (!ok)
        throw runtime_error(why);
}
void call(Code cmd, void *param) {
    auto status = Nkfl_Entry(cmd, param);
    if (status)
        throw runtime_error("Image SDK command " + std::to_string(cmd) + " returned " +
                            std::to_string(status));
}
struct Library {
    Library() {
        NkflLibraryParam open{};
        open.ulSize = sizeof(open);
        open.ulVMMemorySize = 2048; // SDK units are MiB. Already bounded to one RAW per worker.
        open.ulVersion = 0x01000000;
        call(kNkfl_Cmd_OpenLibrary, &open);
    }
    ~Library() { Nkfl_Entry(kNkfl_Cmd_CloseLibrary, nullptr); }
};
struct Session {
    NkflSessionParam file{};
    explicit Session(char *path) {
        file.ulSize = sizeof(file);
        file.ulType = kNkfl_Source_FileName;
        file.pFileInfo = path;
        call(kNkfl_Cmd_OpenSession, &file);
    }
    ~Session() { Nkfl_Entry(kNkfl_Cmd_CloseSession, &file); }
    template <class T> T parameter() const {
        T value{};
        value.ulSize = sizeof(value);
        value.ulSessionID = file.ulSessionID;
        return value;
    }
    template <class T> T read(Code kind) const {
        T value{};
        value.ulSize = sizeof(value);
        auto request = parameter<NkflRawDevelopmentParam>();
        request.ulRawDevelopment = kind;
        request.pData = &value;
        call(kNkfl_Cmd_GetRawDevelopmentParam, &request);
        return value;
    }
    template <class T> void set(Code kind, T value) const {
        value.ulSize = sizeof(value);
        auto request = parameter<NkflRawDevelopmentParam>();
        request.ulRawDevelopment = kind;
        request.pData = &value;
        call(kNkfl_Cmd_RawDevelopment, &request);
    }
};

struct Option {
    const char *name;
    Code code;
};
const Option balance[] = {{"auto", kNkfl_WB_Auto},
                          {"incandescent", kNkfl_WB_Incandescent},
                          {"daylight", kNkfl_WB_DirectSunLight},
                          {"cloudy", kNkfl_WB_Cloudy},
                          {"shade", kNkfl_WB_Shade},
                          {"flash", kNkfl_WB_Flash},
                          {"fluorescent", kNkfl_WB_Flourescent}};
const Option pictures[] = {{"standard", kNkfl_PictureControl_Standard},
                           {"neutral", kNkfl_PictureControl_Neutral},
                           {"vivid", kNkfl_PictureControl_Vivid},
                           {"monochrome", kNkfl_PictureControl_Monochrome},
                           {"portrait", kNkfl_OptionalPictureControl_Portrait},
                           {"landscape", kNkfl_OptionalPictureControl_Landscape},
                           {"flat", kNkfl_PictureControl_Flat},
                           {"auto", kNkfl_PictureControl_Auto},
                           {"rich-portrait", kNkfl_PictureControl_RichTonePortrait},
                           {"flat-mono", kNkfl_PictureControl_FlatMonochrome},
                           {"deep-mono", kNkfl_PictureControl_DeepToneMonochrome},
                           {"flexible", kNkfl_PictureControl_FlexibleColor}};
const Option lighting[] = {{"off", kNkfl_ActiveDLighting_None},
                           {"low", kNkfl_ActiveDLighting_Low},
                           {"normal", kNkfl_ActiveDLighting_Normal},
                           {"high", kNkfl_ActiveDLighting_High},
                           {"extra-high", kNkfl_ActiveDLighting_ExtraHigh},
                           {"extra-high-2", kNkfl_ActiveDLighting_ExtraHigh2}};
const Option noise[] = {
    {"off", kNkfl_NR_OFF}, {"low", kNkfl_NR_Low}, {"normal", kNkfl_NR_Normal}, {"high", kNkfl_NR_High}};
template <size_t N> Code lookup(const Option (&table)[N], const string &name) {
    for (auto &item : table)
        if (name == item.name)
            return item.code;
    throw runtime_error("unsupported choice");
}
Options parse(const char *path) {
    std::ifstream file(path);
    require(file.good(), "cannot read options");
    Options options;
    string line;
    while (std::getline(file, line)) {
        auto i = line.find('=');
        require(i != string::npos && line.size() <= 512 && options.size() < 32 &&
                    options.emplace(line.substr(0, i), line.substr(i + 1)).second,
                "invalid options");
    }
    require(file.eof() && !options.empty(), "incomplete options");
    return options;
}
string take(Options &options, const string &key) {
    auto item = options.extract(key);
    require(!item.empty(), "missing option: " + key);
    return item.mapped();
}
double number(const string &text) {
    size_t n;
    double value = std::stod(text, &n);
    require(n == text.size() && std::isfinite(value), "invalid number");
    return value;
}
template <size_t N> std::array<double, N> values(const string &value) {
    std::istringstream input(value);
    std::array<double, N> result{};
    for (auto &field : result) {
        string token;
        require(bool(std::getline(input, token, ',')), "missing value");
        field = number(token);
    }
    require(input.eof(), "extra values");
    return result;
}
void configure(const Session &s, Options opts, double ev) {
    if (opts.count("process")) {
        auto process = s.parameter<NkflColorProcess>();
        auto v = take(opts, "process");
        require(v == "latest" || v == "camera", "invalid process");
        process.ulColorProcess =
            v == "latest" ? kNkfl_ColorProcess_Latest : kNkfl_ColorProcess_AppliedInCamera;
        call(kNkfl_Cmd_SetColorProcess, &process);
    }
    if (ev != 0) {
        NkflRawDevelopment_ExpComp exposure{};
        exposure.dbExpComp = ev;
        s.set(kNkfl_RawDevelopment_ExpComp, exposure);
    }
    if (opts.count("wb")) {
        NkflRawDevelopment_WBAdj wb{};
        wb.ulMWB = lookup(balance, take(opts, "wb"));
        auto k = opts.count("kelvin") ? number(take(opts, "kelvin")) : 0;
        require(k == 0 || (k >= 2500 && k <= 10000), "invalid white balance");
        wb.lColorTemp = k ? static_cast<long>(k) : -1;
        s.set(kNkfl_RawDevelopment_WBAdjustment, wb);
    }
    if (opts.count("tint")) {
        NkflRawDevelopment_Tint tint{};
        tint.lfTint = number(take(opts, "tint"));
        s.set(kNkfl_RawDevelopment_Tint, tint);
    }
    if (opts.count("adl")) {
        NkflRawDevelopment_ActiveDLighting adl{};
        adl.ulActiveDLighting = lookup(lighting, take(opts, "adl"));
        s.set(kNkfl_RawDevelopment_ActiveDLighting, adl);
    }
    if (opts.count("nr")) {
        NkflRawDevelopment_NR nr{};
        nr.ulNRType = lookup(noise, take(opts, "nr"));
        s.set(kNkfl_RawDevelopment_NR, nr);
    }
    if (opts.count("dehaze")) {
        NkflRawDevelopment_Dehaze haze{};
        const auto strength = number(take(opts, "dehaze"));
        require(strength >= 0 && strength <= 9 && floor(strength) == strength, "invalid dehaze");
        haze.ulDehaze = static_cast<Code>(strength);
        s.set(kNkfl_RawDevelopment_Dehaze, haze);
    }
    if (opts.count("portrait")) {
        auto v = values<2>(take(opts, "portrait"));
        NkflRawDevelopment_PortraitImpressionBalance portrait{};
        portrait.dbHue = v[0];
        portrait.dbBrightness = v[1];
        s.set(kNkfl_RawDevelopment_PortraitImpressionBalance, portrait);
    }
    if (opts.count("grain")) {
        string v = take(opts, "grain");
        auto comma = v.find(',');
        require(comma != string::npos, "invalid grain");
        NkflRawDevelopment_FilmGrain grain{};
        const auto strength = number(v.substr(0, comma));
        require(strength >= 0 && strength <= 6 && floor(strength) == strength, "invalid grain");
        grain.ulFilmGrainIntensity = static_cast<Code>(strength);
        const Option sizes[] = {{"small", kNkfl_FilmGrainSize_Small},
                                {"medium", kNkfl_FilmGrainSize_Medium},
                                {"large", kNkfl_FilmGrainSize_Large}};
        grain.ulFilmGrainSize = lookup(sizes, v.substr(comma + 1));
        s.set(kNkfl_RawDevelopment_FilmGrain, grain);
    }
    if (opts.count("picture") ||
        std::any_of(opts.begin(), opts.end(), [](const auto &x) { return x.first.find("pc-") == 0; })) {
        auto pc = s.read<NkflRawDevelopment_PictureControl>(kNkfl_RawDevelopment_PictureControl);
        if (opts.count("picture")) {
            pc.ulPictureControl = lookup(pictures, take(opts, "picture"));
            s.set(kNkfl_RawDevelopment_PictureControl, pc);
            pc = s.read<NkflRawDevelopment_PictureControl>(kNkfl_RawDevelopment_PictureControl);
        }
        bool changed = false;
        auto adjust = [&](const char *key, double &field, bool *automatic = nullptr) {
            if (!opts.count(key))
                return;
            auto value = number(take(opts, key));
            if (value == field && (!automatic || !*automatic))
                return;
            if (automatic)
                *automatic = false;
            field = value;
            changed = true;
        };
        adjust("pc-contrast", pc.dbContrast, &pc.bContrastAuto);
        adjust("pc-brightness", pc.dbBrightness);
        adjust("pc-saturation", pc.dbSaturation, &pc.bSaturationAuto);
        adjust("pc-hue", pc.dbHue);
        adjust("pc-clarity", pc.dbClarity, &pc.bClarityAuto);
        adjust("pc-sharpness", pc.dbSharpness, &pc.bSharpessAuto);
        adjust("pc-mid-sharp", pc.dbMiddleRangeSharp);
        if (pc.ulPictureControl == kNkfl_PictureControl_FlexibleColor) {
            auto &f = pc.flc_dbParams;
            if (opts.count("flex-tone")) {
                auto v = values<6>(take(opts, "flex-tone"));
                f.dbContrast = v[0];
                f.dbHighlight = v[1];
                f.dbShadow = v[2];
                f.dbWhiteLevel = v[3];
                f.dbBlackLevel = v[4];
                f.dbSaturation = v[5];
                changed = true;
            }
            if (opts.count("flex-mixer")) {
                auto v = values<24>(take(opts, "flex-mixer"));
                for (size_t i = 0; i < v.size(); ++i)
                    f.dbColorBlender[i / 3][i % 3] = v[i];
                changed = true;
            }
            if (opts.count("flex-grading")) {
                auto v = values<9>(take(opts, "flex-grading"));
                for (size_t i = 0; i < v.size(); ++i)
                    f.dbColorGrading[i / 3][i % 3] = v[i];
                changed = true;
            }
            if (opts.count("flex-shared")) {
                auto v = values<2>(take(opts, "flex-shared"));
                f.dbBlending = v[0];
                f.dbBalance = v[1];
                changed = true;
            }
        }
        if (changed) {
            require(pc.ulPictureControl != kNkfl_PictureControl_AsShot, "select a Picture Control first");
            pc.bApplyQuickAdjust = pc.bApplyQuickSharp = false;
            s.set(kNkfl_RawDevelopment_PictureControl, pc);
        }
    }
    if (!opts.empty())
        throw runtime_error("unsupported setting: " + opts.begin()->first);
}

// Create exclusively in the host's private scratch folder. Never publish on failure.
struct Output {
    const char *path;
    FILE *file;
    explicit Output(const char *path) : path(path), file(fopen(path, "wbx")) {
        require(file != nullptr, "cannot create output");
    }
    void write(const void *data, size_t n) { require(fwrite(data, 1, n, file) == n, "output failure"); }
    void finish() {
        bool ok = fclose(file) == 0;
        file = nullptr;
        if (!ok)
            unlink(path);
        require(ok, "could not close output");
    }
    ~Output() {
        if (file) {
            fclose(file);
            unlink(path);
        }
    }
};
void text_file(const char *path, const string &text) {
    Output out(path);
    out.write(text.data(), text.size());
    out.finish();
}
struct RenderTarget {
    string profile;
    Code w=0,h=0;
    bool left=false,right=false;
};
RenderTarget setup(const Session &s, const char *icc, unsigned edge) {
    std::ifstream input(icc, std::ios::binary | std::ios::ate);
    auto len = input.tellg();
    require(len > 0 && len <= 4 * 1024 * 1024, "invalid ICC length");
    string profile(len, 0);
    input.seekg(0);
    require(bool(input.read(profile.data(), len)), "cannot read ICC");
    auto color = s.parameter<NkflOutputProfileParam>();
    require(strlen(icc) < sizeof(color.OutputProfile), "ICC path too long");
    memcpy(color.OutputProfile, icc, strlen(icc) + 1);
    color.ulRenderingIntent = kNkfl_RenderingIntent_Relative;
    call(kNkfl_Cmd_SetOutputProfile, &color);
    auto info = s.parameter<NkflImageInfoParam>();
    call(kNkfl_Cmd_GetImageInfo, &info);
    auto longest = std::max(info.ulWidth, info.ulHeight);
    if (edge && edge < longest) {
        auto scale = double(edge) / longest;
        info.ulWidth = std::max(1L, lround(info.ulWidth * scale));
        info.ulHeight = std::max(1L, lround(info.ulHeight * scale));
    }
    // SetImageInfo takes a RELATIVE turn. Asking the SDK for a whole portrait
    // raster can stall its tile scheduler. Undo its quarter turn, verify the
    // new orientation and stream the same RGB16 codes back in as-shot order.
    const auto orientation = info.ulOrientation;
    const bool left = orientation == kNkfl_Orientation_CW270;
    const bool right = orientation == kNkfl_Orientation_CW90;
    info.ulOrientation = left    ? kNkfl_Orientation_CW90
                         : right ? kNkfl_Orientation_CW270
                                 : kNkfl_Orientation_CW0;
    info.ulByteDepth = 2;
    call(kNkfl_Cmd_SetImageInfo, &info);
    call(kNkfl_Cmd_GetImageInfo, &info);
    auto w = info.ulWidth, h = info.ulHeight;
    require(w && h && w <= 32767 && h <= 32767 && w * h <= 100000000 && info.ulByteDepth == 2 &&
                info.ulColor == kNkfl_Color_RGB,
            "expected RGB16");
    return {std::move(profile),w,h,left,right};
}
void pixels(const Session &s,const RenderTarget &target,const char *path) {
    auto w=target.w,h=target.h;
    auto left=target.left,right=target.right;
    const auto &profile=target.profile;
    auto info=s.parameter<NkflImageInfoParam>();
    call(kNkfl_Cmd_GetImageInfo,&info);
    require(info.ulWidth==w && info.ulHeight==h && info.ulByteDepth==2 &&
            info.ulColor==kNkfl_Color_RGB,"preview dimensions changed");
    std::vector<uint16_t> rgb(w * h * 3);
    auto image = s.parameter<NkflImageParam>();
    image.rectArea.right = w;
    image.rectArea.bottom = h;
    image.ulDataSize = rgb.size() * 2;
    image.pData = rgb.data();
    call(kNkfl_Cmd_GetImageData, &image);
    require(image.ulDataSize == rgb.size() * 2, "incomplete RGB16");
    Output out(path);
    uint32_t header[] = {uint32_t(w), uint32_t(h), uint32_t(profile.size())};
    if (left || right) {
        require(info.ulOrientation == kNkfl_Orientation_CW0, "unexpected SDK rotation");
        std::swap(header[0], header[1]);
    }
    out.write("NFRGB16", 8);
    out.write(header, sizeof(header));
    out.write(profile.data(), profile.size());
    if (!left && !right) {
        out.write(rgb.data(), image.ulDataSize);
    } else {
        // A short strip keeps adjacent reads together and avoids a second
        // full-resolution frame allocation on unified-memory machines.
        constexpr Code rows = 32;
        std::vector<uint16_t> strip(3 * h * rows);
        for (Code start = 0; start < w; start += rows) {
            Code count = std::min(rows, w - start);
            for (Code x = 0; x < h; ++x) {
                auto src = rgb.data() + 3 * ((left ? x : h - 1 - x) * w);
                for (Code dy = 0; dy < count; ++dy) {
                    Code y = start + dy;
                    std::memcpy(strip.data() + 3 * (dy * h + x), src + 3 * (left ? w - 1 - y : y), 6);
                }
            }
            out.write(strip.data(), 6 * h * count);
        }
    }
    out.finish();
}
void render(const Session &s,const char *icc,unsigned edge,const char *path) {
    auto target=setup(s,icc,edge);
    pixels(s,target,path);
}
// The host only enables this protocol for a specifically verified camera and
// simple raw adjustments. A different set of controls starts a clean session.
bool simple_preview(const Options &opts) {
    for (const auto &item:opts)
        if (item.first!="wb" && item.first!="kelvin" && item.first!="tint")
            return false;
    return true;
}
bool same_keys(const Options &a,const Options &b) {
    if (a.size()!=b.size()) return false;
    for (const auto &item:a) if (!b.count(item.first)) return false;
    return true;
}
void preview_series(char *source,unsigned edge,const char *icc,const string &dir,FILE *protocol) {
    require(edge>0 && edge<=2048,"preview size");
    std::unique_ptr<Session> session;
    RenderTarget target;
    NkflRawDevelopment_ExpComp original{};
    Options previous;
    uint64_t last=0;
    double previousEv=0.;
    while (true) {
        // No idle SDK handles left resident. EOF is also normal retirement.
        pollfd input{STDIN_FILENO,POLLIN,0};
        const auto ready=poll(&input,1,8000);
        if (ready<=0 || !(input.revents&POLLIN)) return;
        string line;
        if (!std::getline(std::cin,line)) return;
        require(!line.empty() && line.size()<=18 && line.find_first_not_of("0123456789")==string::npos,"invalid preview request");
        auto seq=std::stoull(line);
        require(seq>last,"preview sequence");last=seq;
        string prefix=dir+"/request-"+line;
        std::ifstream inputFile(prefix+".txt");
        string evLine;
        require(bool(std::getline(inputFile,evLine)),"missing preview exposure");
        double ev=number(evLine);
        Options opts;
        string entry;
        while(std::getline(inputFile,entry)) {
            auto pos=entry.find('=');
            require(entry.size()<=512 && opts.size()<32 && pos!=string::npos &&
                opts.emplace(entry.substr(0,pos),entry.substr(pos+1)).second,"invalid preview option");
        }
        require(inputFile.eof() && simple_preview(opts),"unsupported preview options");
        if (!session || !same_keys(previous,opts)) {
            session.reset();
            session=std::make_unique<Session>(source);
            original=session->read<NkflRawDevelopment_ExpComp>(kNkfl_RawDevelopment_ExpComp);
            configure(*session,opts,ev);
            target=setup(*session,icc,edge);
        } else {
            if (ev!=previousEv) {
                auto exp=original;
                exp.dbExpComp=ev==0?original.dbExpComp:ev;
                session->set(kNkfl_RawDevelopment_ExpComp,exp);
            }
            if (opts!=previous) configure(*session,opts,0.);
        }
        previous=opts;previousEv=ev;
        pixels(*session,target,(prefix+".rgb16").c_str());
        require(fprintf(protocol,"OK %llu\n",seq)>0 && fflush(protocol)==0,"preview reply failed");
    }
}
string probe(const Session &s) {
    std::ostringstream out;
    out << "schema=1\n" << std::boolalpha;
    auto info = s.parameter<NkflRawDevelopmentInfo>();
    call(kNkfl_Cmd_GetRawDevelopmentInfo, &info);
    auto has = [&](Code id) { return (info.ulRawDevelopmentInfo & id) != 0; };
    out << "adl_available=" << has(kNkfl_RawDevelopment_ActiveDLighting) << "\n";
    out << "nr_available=" << has(kNkfl_RawDevelopment_NR) << "\n";
    auto proc = s.parameter<NkflColorProcess>();
    if (!Nkfl_Entry(kNkfl_Cmd_GetColorProcess, &proc))
        out << "color_process=" << (proc.ulColorProcess == kNkfl_ColorProcess_Latest ? 1 : 2) << "\n";
    if (has(kNkfl_RawDevelopment_WBAdjustment)) {
        out << "wb_ranges=[";
        for (size_t i = 0; i < std::size(balance); ++i) {
            auto r = s.parameter<NkflColorTempRangeParam>();
            r.ulMWB = balance[i].code;
            if (!Nkfl_Entry(kNkfl_Cmd_GetColorTempRange, &r) && r.ulMinColorTemp &&
                r.ulMaxColorTemp <= 65535 && r.ulMinColorTemp <= r.ulDefalut &&
                r.ulDefalut <= r.ulMaxColorTemp)
                out << "[" << i + 1 << "," << r.ulMinColorTemp << "," << r.ulMaxColorTemp << ","
                    << r.ulDefalut << "],";
        }
        out << "]\n";
        auto wb = s.read<NkflRawDevelopment_WBAdj>(kNkfl_RawDevelopment_WBAdjustment);
        if (wb.lColorTemp > 0 && wb.lColorTemp <= 65535)
            out << "wb_kelvin=" << wb.lColorTemp << "\n";
    }
    if (has(kNkfl_RawDevelopment_Tint)) {
        auto t = s.read<NkflRawDevelopment_Tint>(kNkfl_RawDevelopment_Tint);
        out << "tint=[" << t.lfTint << ",-12,12,0.25]\n";
    }
    if (has(kNkfl_RawDevelopment_Dehaze)) {
        auto d = s.read<NkflRawDevelopment_Dehaze>(kNkfl_RawDevelopment_Dehaze);
        if (d.ulDehaze <= 9)
            out << "dehaze=" << d.ulDehaze << "\n";
    }
    if (has(kNkfl_RawDevelopment_PortraitImpressionBalance)) {
        auto p = s.read<NkflRawDevelopment_PortraitImpressionBalance>(
            kNkfl_RawDevelopment_PortraitImpressionBalance);
        out << "portrait=[" << p.dbHue << "," << p.dbBrightness << "]\n";
    }
    if (has(kNkfl_RawDevelopment_FilmGrain)) {
        auto g = s.read<NkflRawDevelopment_FilmGrain>(kNkfl_RawDevelopment_FilmGrain);
        if (g.ulFilmGrainIntensity <= 6 && g.ulFilmGrainSize <= 2)
            out << "grain=[" << g.ulFilmGrainIntensity << "," << g.ulFilmGrainSize << "]\n";
    }
    if (has(kNkfl_RawDevelopment_PictureControl)) {
        auto list = s.parameter<NkflPictureControlList>();
        if (!Nkfl_Entry(kNkfl_Cmd_GetPictureControlList, &list) && list.ulListCount &&
            list.ulListCount < 1024) {
            std::vector<NkflPicConListItem> items(list.ulListCount);
            list.pulListItems = items.data();
            call(kNkfl_Cmd_GetPictureControlList, &list);
            require(list.ulListCount <= items.size(), "invalid Picture Control list");
            out << "picture_modes=[";
            for (size_t i = 0; i < std::size(pictures); ++i)
                for (Code j = 0; j < list.ulListCount; ++j)
                    if (pictures[i].code == list.pulListItems[j].ulID)
                        out << i + 1 << ",";
            out << "]\n";
        }
        auto pc = s.read<NkflRawDevelopment_PictureControl>(kNkfl_RawDevelopment_PictureControl);
        if (pc.ulPictureControl == kNkfl_PictureControl_FlexibleColor) {
            auto &f = pc.flc_dbParams;
            out << "flex_tone=[" << f.dbContrast << "," << f.dbHighlight << "," << f.dbShadow << ","
                << f.dbWhiteLevel << "," << f.dbBlackLevel << "," << f.dbSaturation << "]\n";
            out << "flex_mixer=[";
            for (const auto &row : f.dbColorBlender)
                for (auto v : row)
                    out << v << ",";
            out << "]\nflex_grading=[";
            for (const auto &row : f.dbColorGrading)
                for (auto v : row)
                    out << v << ",";
            out << "]\nflex_shared=[" << f.dbBlending << "," << f.dbBalance << "]\n";
        }
        auto r = s.parameter<NkflRawDevelopmentRange>();
        if (!Nkfl_Entry(kNkfl_Cmd_GetRawDevelopmentRange, &r)) {
            auto numeric = [&](const char *key, double value, double lo, double hi, double step) {
                if (step > 0 && lo < hi && lo <= value && value <= hi)
                    out << key << "=[" << value << "," << lo << "," << hi << "," << step << "]\n";
            };
            if (!pc.bContrastAuto)
                numeric("pc_contrast", pc.dbContrast, r.dbMinContrast, r.dbMaxContrast, r.dbStepContrast);
            if (!pc.bSaturationAuto)
                numeric("pc_saturation", pc.dbSaturation, r.dbMinSaturation, r.dbMaxSaturation,
                        r.dbStepSaturation);
            if (!pc.bSharpessAuto)
                numeric("pc_sharpness", pc.dbSharpness, r.dbMinSharpening, r.dbMaxSharpening,
                        r.dbStepSharpening);
            if (!pc.bClarityAuto)
                numeric("pc_clarity", pc.dbClarity, r.dbMinClarity, r.dbMaxClarity, r.dbStepClarity);
            numeric("pc_brightness", pc.dbBrightness, r.dbMinBrightness, r.dbMaxBrightness,
                    r.dbStepBrightness);
            numeric("pc_hue", pc.dbHue, r.dbMinHue, r.dbMaxHue, r.dbStepHue);
            numeric("pc_mid_sharp", pc.dbMiddleRangeSharp, r.dbMinMiddleRangeSharp, r.dbMaxMiddleRangeSharp,
                    r.dbStepMiddleRangeSharp);
        }
    }
    return out.str();
}
const char *manifest = R"(schema=1
adapter_name="NefKon Mac / Nikon Image SDK 1.47.1"
adapter_version="1.1"
render_protocols=[1,2,3]
runtime_name="libImgSDK.dylib"
runtime_version="1390.3.0.0"
required_files=["libImgSDK.dylib","Elm.framework","libRCSigProc.dylib","libtbb.dylib","libtbbmalloc.dylib","libboost_atomic-clang-darwin170-mt-1_82.dylib","libboost_filesystem-clang-darwin170-mt-1_82.dylib","libboost_system-clang-darwin170-mt-1_82.dylib","libboost_thread-clang-darwin170-mt-1_82.dylib","prm.bin"]
)";
} // namespace
int main(int argc, char **argv) try {
    require(argc >= 3, "missing arguments");
    string action = argv[1];
    // Some SDK releases print diagnostics to stdout during initialization.
    // Reserve the original pipe for structured responses before loading SDK.
    std::unique_ptr<FILE,decltype(&fclose)> protocol(nullptr,&fclose);
    if (action=="--nefkon-preview-v3") {
        const int reply=dup(STDOUT_FILENO);
        require(reply>=0 && dup2(STDERR_FILENO,STDOUT_FILENO)>=0,"preview pipe setup");
        protocol.reset(fdopen(reply,"w"));
        require(bool(protocol),"preview reply channel");
    }
    Library library;
    if (action == "--nefkon-provider-info-v1" && argc == 3) {
        text_file(argv[2], manifest);
    } else if (action == "--nefkon-preview-v3" && argc == 6) {
        double edge=number(argv[3]);
        require(edge>0 && edge<=2048 && floor(edge)==edge,"invalid preview size");
        preview_series(argv[2],static_cast<unsigned>(edge),argv[4],argv[5],protocol.get());
    } else if (action == "--nefkon-probe-v1" && argc == 5) {
        Session session(argv[2]);
        std::ifstream options(argv[4]);
        require(options.good(), "missing selection");
        if (options.peek() != EOF)
            configure(session, parse(argv[4]), 0);
        text_file(argv[3], probe(session));
    } else {
        require((action == "--nefkon-render-v1" && argc == 7) ||
                    (action == "--nefkon-render-v2" && argc == 8),
                "invalid protocol");
        Session session(argv[2]);
        configure(session, argc == 8 ? parse(argv[7]) : Options{}, number(argv[3]));
        double edge = number(argv[4]);
        require(edge >= 0 && edge <= 32768 && floor(edge) == edge, "invalid preview size");
        render(session, argv[5], static_cast<unsigned>(edge), argv[6]);
    }
    return 0;
} catch (const std::exception &error) {
    fprintf(stderr, "%s\n", error.what());
    return 1;
}
