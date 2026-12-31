# LGTV Companion registration manifest

Portions adapted from [LGTV Companion v5.7.0](https://github.com/JPersson77/LGTVCompanion/tree/368165b8acd499cac332392947fec51698a1a5c5) by Jörgen Persson. Copyright (c) 2021-2026 Jörgen Persson. MIT licensed. See [LICENSE](LICENSE).

The source revision is `368165b8acd499cac332392947fec51698a1a5c5`. The `manifest.json` file contains only the public `payload.manifest` object of `LG_HANDSHAKE_PAIRED_V3` from [Common/lg_api.h](https://github.com/JPersson77/LGTVCompanion/blob/368165b8acd499cac332392947fec51698a1a5c5/Common/lg_api.h#L4). C++ escaping and the enclosing registration message were removed. The JSON was reformatted. Permissions are unchanged.

LGKeys implements the protocol in Rust, using the settings and alert message formats in `LGTV Companion Console/Console.cpp` and reading the existing Device1 fields described in `Common/preferences.cpp`. No Companion binaries or C++ libraries are bundled. Include the complete MIT license above with distributed copies.
