"""Matched WIC probe for CPython, using only its standard library.

The native probes perform these same COM calls and decode full BGRA32 images.
Keep codec work identical: this is a comparison of the runtimes around WIC,
not a comparison between Pillow, Qt, or Rust decoder libraries.
"""

import ctypes
import json
import sys
import time


HRESULT = ctypes.c_int32
UINT = ctypes.c_uint32
VOID_P = ctypes.c_void_p
POINTER_P = ctypes.POINTER(VOID_P)


class GUID(ctypes.Structure):
    _fields_ = [
        ("data1", ctypes.c_uint32),
        ("data2", ctypes.c_uint16),
        ("data3", ctypes.c_uint16),
        ("data4", ctypes.c_ubyte * 8),
    ]


def guid(data1, data2, data3, *data4):
    return GUID(data1, data2, data3, (ctypes.c_ubyte * 8)(*data4))


# Values and method positions come from Microsoft's wincodec.h interfaces.
CLSID_WIC_IMAGING_FACTORY = guid(
    0xCACAF262, 0x9370, 0x4615, 0xA1, 0x3B, 0x9F, 0x55, 0x39, 0xDA, 0x4C, 0x0A
)
IID_WIC_IMAGING_FACTORY = guid(
    0xEC5EC8A9, 0xC395, 0x4314, 0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70
)
PIXEL_FORMAT_BGRA32 = guid(
    0x6FDDC324, 0x4E03, 0x4BFE, 0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0F
)

ole32 = ctypes.WinDLL("ole32")
ole32.CoInitializeEx.argtypes = [VOID_P, UINT]
ole32.CoInitializeEx.restype = HRESULT
ole32.CoCreateInstance.argtypes = [
    ctypes.POINTER(GUID), VOID_P, UINT, ctypes.POINTER(GUID), POINTER_P
]
ole32.CoCreateInstance.restype = HRESULT
ole32.CoUninitialize.argtypes = []
ole32.CoUninitialize.restype = None

# Uninitialized allocation followed by one explicit fill matches native probes'
# vector/Vec 0xA5 initialization. A zero-filled ctypes array followed by memset
# would unfairly introduce a second whole-buffer write in the Python probe.
raw_malloc = ctypes.pythonapi.PyMem_RawMalloc
raw_malloc.argtypes = [ctypes.c_size_t]
raw_malloc.restype = VOID_P
raw_free = ctypes.pythonapi.PyMem_RawFree
raw_free.argtypes = [VOID_P]
raw_free.restype = None


def com_method(index, result_type, *argument_types):
    """Create a typed COM vtable call; every COM method receives ``this``."""
    prototype = ctypes.WINFUNCTYPE(result_type, VOID_P, *argument_types)

    def invoke(interface, *arguments):
        table = ctypes.cast(interface, ctypes.POINTER(ctypes.POINTER(VOID_P))).contents
        return prototype(table[index])(interface, *arguments)

    return invoke


release = com_method(2, ctypes.c_uint32)
create_decoder = com_method(
    3, HRESULT, ctypes.c_wchar_p, ctypes.POINTER(GUID), UINT, UINT, POINTER_P
)
create_converter = com_method(10, HRESULT, POINTER_P)
get_frame = com_method(13, HRESULT, UINT, POINTER_P)
get_size = com_method(3, HRESULT, ctypes.POINTER(UINT), ctypes.POINTER(UINT))
copy_pixels = com_method(7, HRESULT, VOID_P, UINT, UINT, VOID_P)
initialize_converter = com_method(
    8, HRESULT, VOID_P, ctypes.POINTER(GUID), UINT, VOID_P, ctypes.c_double, UINT
)


def check(result, operation):
    if result < 0:
        raise RuntimeError(f"{operation} failed (HRESULT 0x{result & 0xFFFFFFFF:08x})")


def checksum(pixels):
    value = 14695981039346656037
    prime = 1099511628211
    mask = (1 << 64) - 1
    for index in range(0, len(pixels), 4096):
        value = ((value ^ pixels[index]) * prime) & mask
    last = len(pixels) - 1
    if last % 4096 != 0:
        value = ((value ^ pixels[last]) * prime) & mask
    return value


def decode(factory, path):
    started = time.perf_counter_ns()
    decoder, frame, converter = VOID_P(), VOID_P(), VOID_P()
    address = None
    pixels = None
    try:
        check(
            create_decoder(factory, path, None, 0x80000000, 0, ctypes.byref(decoder)),
            "CreateDecoderFromFilename",
        )
        check(get_frame(decoder, 0, ctypes.byref(frame)), "GetFrame")
        check(create_converter(factory, ctypes.byref(converter)), "CreateFormatConverter")
        check(
            initialize_converter(
                converter, frame, ctypes.byref(PIXEL_FORMAT_BGRA32), 0, None, 0.0, 0
            ),
            "FormatConverter.Initialize",
        )
        width, height = UINT(), UINT()
        check(get_size(converter, ctypes.byref(width), ctypes.byref(height)), "GetSize")
        stride = width.value * 4
        length = stride * height.value
        if not width.value or not height.value or stride > 0xFFFFFFFF or length > 0xFFFFFFFF:
            raise RuntimeError("Image dimensions exceed WIC CopyPixels limits")
        address = raw_malloc(length)
        if not address:
            raise MemoryError(f"Cannot allocate {length} output bytes")
        ctypes.memset(address, 0xA5, length)
        pixels = (ctypes.c_ubyte * length).from_address(address)
        check(copy_pixels(converter, None, stride, length, address), "CopyPixels")
        checksum_started = time.perf_counter_ns()
        image_hash = checksum(pixels)
        stop = time.perf_counter_ns()
        return {
            "path": path,
            "width": width.value,
            "height": height.value,
            "decode_ms": (stop - started) / 1_000_000,
            "checksum": image_hash,
            # Included in decode_ms, and exposed to explain Python loop cost.
            "checksum_ms": (stop - checksum_started) / 1_000_000,
        }
    finally:
        # Match native image lifetime: the image timer stops before cleanup;
        # the enclosing batch timer includes all this per-image cleanup.
        pixels = None
        if address:
            raw_free(address)
        for interface in (converter, frame, decoder):
            if interface:
                release(interface)


def run(arguments):
    if arguments == ["--ready"]:
        print('{"mode":"ready"}', flush=True)
        return 0
    if len(arguments) < 2 or arguments[0] != "--decode":
        print(json.dumps({"error": "Usage: main.py --ready | --decode IMAGE..."}),
              file=sys.stderr, flush=True)
        return 2

    started = time.perf_counter_ns()
    check(ole32.CoInitializeEx(None, 0), "CoInitializeEx")
    factory = VOID_P()
    try:
        check(
            ole32.CoCreateInstance(
                ctypes.byref(CLSID_WIC_IMAGING_FACTORY), None, 1,
                ctypes.byref(IID_WIC_IMAGING_FACTORY), ctypes.byref(factory),
            ),
            "CoCreateInstance(WICImagingFactory)",
        )
        images = [decode(factory, path) for path in arguments[1:]]
        total_ms = (time.perf_counter_ns() - started) / 1_000_000
        # JSON serialization, factory release, and COM apartment teardown are
        # outside the internal batch timer in all three implementations.
        print(json.dumps({"mode": "decode", "images": images, "total_ms": total_ms}),
              flush=True)
    finally:
        if factory:
            release(factory)
        ole32.CoUninitialize()
    return 0


if __name__ == "__main__":
    try:
        # Write non-ASCII paths as UTF-8, matching the native JSON protocol.
        sys.stdout.reconfigure(encoding="utf-8")
        sys.stderr.reconfigure(encoding="utf-8")
        raise SystemExit(run(sys.argv[1:]))
    except Exception as error:
        print(json.dumps({"error": str(error)}), file=sys.stderr, flush=True)
        raise SystemExit(1)
