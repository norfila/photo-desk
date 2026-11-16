#ifndef NOMINMAX
#define NOMINMAX
#endif
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <objbase.h>
#include <shellapi.h>
#include <wincodec.h>

#include <chrono>
#include <cstdint>
#include <iomanip>
#include <iostream>
#include <limits>
#include <sstream>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace {
using Clock = std::chrono::steady_clock;

// Use the same Windows decoder and pixel format as the Rust benchmark. This
// deliberately measures language/runtime overhead around an identical codec.
template <class T> class ComPtr {
public:
    ComPtr() = default;
    ~ComPtr() { if (ptr_) ptr_->Release(); }
    ComPtr(const ComPtr&) = delete;
    ComPtr& operator=(const ComPtr&) = delete;
    T* operator->() const { return ptr_; }
    T* get() const { return ptr_; }
    T** put() { return &ptr_; }
private:
    T* ptr_ = nullptr;
};

void check(HRESULT value, const char* operation) {
    if (FAILED(value)) {
        std::ostringstream message;
        message << operation << " failed (HRESULT 0x" << std::hex
                << static_cast<std::uint32_t>(value) << ")";
        throw std::runtime_error(message.str());
    }
}

std::string utf8(const std::wstring& value) {
    if (value.empty()) return {};
    const int length = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS,
        value.data(), static_cast<int>(value.size()), nullptr, 0, nullptr, nullptr);
    if (!length) throw std::runtime_error("Cannot convert argument to UTF-8");
    std::string result(static_cast<std::size_t>(length), '\0');
    WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(),
        static_cast<int>(value.size()), result.data(), length, nullptr, nullptr);
    return result;
}

std::string json_string(const std::string& value) {
    std::ostringstream result;
    result << '"';
    for (unsigned char byte : value) {
        switch (byte) {
        case '"': result << "\\\""; break;
        case '\\': result << "\\\\"; break;
        case '\b': result << "\\b"; break;
        case '\f': result << "\\f"; break;
        case '\n': result << "\\n"; break;
        case '\r': result << "\\r"; break;
        case '\t': result << "\\t"; break;
        default:
            if (byte < 0x20) {
                result << "\\u00" << std::hex << std::setw(2)
                       << std::setfill('0') << static_cast<unsigned int>(byte)
                       << std::dec;
            } else {
                result << static_cast<char>(byte);
            }
        }
    }
    result << '"';
    return result.str();
}

std::uint64_t checksum(const std::vector<BYTE>& pixels) {
    std::uint64_t value = UINT64_C(14695981039346656037);
    constexpr std::uint64_t prime = UINT64_C(1099511628211);
    for (std::size_t index = 0; index < pixels.size(); index += 4096) {
        value = (value ^ pixels[index]) * prime;
    }
    const std::size_t last = pixels.size() - 1;
    if (last % 4096 != 0) value = (value ^ pixels[last]) * prime;
    return value;
}

struct DecodeResult {
    std::wstring path;
    UINT width;
    UINT height;
    double decode_ms;
    std::uint64_t checksum;
};

DecodeResult decode(IWICImagingFactory* factory, const std::wstring& path) {
    const auto start = Clock::now();
    ComPtr<IWICBitmapDecoder> decoder;
    check(factory->CreateDecoderFromFilename(path.c_str(), nullptr, GENERIC_READ,
        WICDecodeMetadataCacheOnDemand, decoder.put()), "CreateDecoderFromFilename");
    ComPtr<IWICBitmapFrameDecode> frame;
    check(decoder->GetFrame(0, frame.put()), "GetFrame");
    ComPtr<IWICFormatConverter> converter;
    check(factory->CreateFormatConverter(converter.put()), "CreateFormatConverter");
    check(converter->Initialize(frame.get(), GUID_WICPixelFormat32bppBGRA,
        WICBitmapDitherTypeNone, nullptr, 0.0, WICBitmapPaletteTypeCustom),
        "FormatConverter.Initialize");
    UINT width = 0;
    UINT height = 0;
    check(converter->GetSize(&width, &height), "GetSize");
    const std::uint64_t stride64 = static_cast<std::uint64_t>(width) * 4;
    const std::uint64_t bytes64 = stride64 * height;
    if (!width || !height || stride64 > std::numeric_limits<UINT>::max()
        || bytes64 > std::numeric_limits<UINT>::max()) {
        throw std::runtime_error("Image dimensions exceed WIC CopyPixels limits");
    }
    // Nonzero initialization matches Rust vec![0xA5_u8; length] and forces
    // both allocators to touch the output pages before WIC overwrites them.
    std::vector<BYTE> pixels(static_cast<std::size_t>(bytes64), 0xA5);
    check(converter->CopyPixels(nullptr, static_cast<UINT>(stride64),
        static_cast<UINT>(bytes64), pixels.data()), "CopyPixels");
    const auto hash = checksum(pixels);
    const auto stop = Clock::now();
    return {path, width, height,
        std::chrono::duration<double, std::milli>(stop - start).count(), hash};
}
} // namespace

int main() {
    int argument_count = 0;
    LPWSTR* arguments = CommandLineToArgvW(GetCommandLineW(), &argument_count);
    if (!arguments) {
        std::cerr << "{\"error\":\"CommandLineToArgvW failed\"}\n";
        return 1;
    }
    std::vector<std::wstring> args;
    for (int index = 1; index < argument_count; ++index) args.emplace_back(arguments[index]);
    LocalFree(arguments);
    if (args.size() == 1 && args[0] == L"--ready") {
        std::cout << "{\"mode\":\"ready\"}\n";
        std::cout.flush();
        return 0;
    }
    if (args.size() < 2 || args[0] != L"--decode") {
        std::cerr << "{\"error\":\"Usage: cpp_wic.exe --ready | --decode IMAGE...\"}\n";
        return 2;
    }

    bool initialized = false;
    try {
        const auto total_start = Clock::now();
        check(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "CoInitializeEx");
        initialized = true;
        ComPtr<IWICImagingFactory> factory;
        check(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER,
            IID_IWICImagingFactory, reinterpret_cast<void**>(factory.put())),
            "CoCreateInstance(WICImagingFactory)");
        std::vector<DecodeResult> results;
        for (std::size_t index = 1; index < args.size(); ++index) {
            results.push_back(decode(factory.get(), args[index]));
        }
        const double total_ms = std::chrono::duration<double, std::milli>(
            Clock::now() - total_start).count();
        std::cout << std::fixed << std::setprecision(6)
                  << "{\"mode\":\"decode\",\"images\":[";
        for (std::size_t index = 0; index < results.size(); ++index) {
            if (index) std::cout << ',';
            const auto& item = results[index];
            std::cout << "{\"path\":" << json_string(utf8(item.path))
                      << ",\"width\":" << item.width
                      << ",\"height\":" << item.height
                      << ",\"decode_ms\":" << item.decode_ms
                      << ",\"checksum\":" << item.checksum << '}';
        }
        std::cout << "],\"total_ms\":" << total_ms << "}\n";
        std::cout.flush();
        // Destruction of the factory precedes CoUninitialize at scope exit.
    } catch (const std::exception& error) {
        if (initialized) CoUninitialize();
        std::cerr << "{\"error\":" << json_string(error.what()) << "}\n";
        return 1;
    }
    if (initialized) CoUninitialize();
    return 0;
}
