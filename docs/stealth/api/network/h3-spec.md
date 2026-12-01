---
title: "network::spec::h3_spec"
sidebarTitle: "H3Spec"
description: "HTTP/3 and QUIC specification parameters: transport parameters, SETTINGS frame entries, and pseudo-header ordering."
---

<Badge color="orange">Experimental</Badge> <Badge color="blue">Layer: network::spec</Badge>

`seleniumbase_rs_stealth::network::spec::h3_spec` (`src/network/spec/h3_spec.rs`) models the wire-level parameters of modern Chromium HTTP/3 implementations: QUIC transport parameters in wire order, HTTP/3 SETTINGS frame entries, and pseudo-header sequence.

## Specification Model

### `H3Spec`

```rust
use seleniumbase_rs_stealth::network::spec::H3Spec;
use seleniumbase_rs_stealth::identity::fingerprint::OsType;

// Current stable Chromium HTTP/3 spec (or named baselines)
let spec = H3Spec::current_stable();
let c156 = H3Spec::chrome_156_macos();
let c157 = H3Spec::chrome_157_macos();
assert_eq!(spec.pseudo_headers(), &[":method", ":authority", ":scheme", ":path"]);

// Target specific Chromium version and OS
let macos_spec = H3Spec::chrome(157, OsType::Macos);
assert_eq!(macos_spec.major, 157);
assert_eq!(c156.initial_packet_size, Some(1250));
assert_eq!(c157.pseudo_headers(), &[":method", ":authority", ":scheme", ":path"]);
```

Constructors, builders, and inspectors on `H3Spec`:

- `H3Spec::new(transport_parameters, settings, pseudo_headers)` / `H3Spec::new_with_version(major, os, transport_parameters, settings, pseudo_headers)`: Validates non-empty `pseudo_headers` (`H3SpecError::EmptyPseudoHeaders`) and unique `SETTINGS` IDs (`H3SpecError::DuplicateSetting(id)`).
- `spec.with_initial_packet_size(size)`: Sets `initial_packet_size`.
- `H3Spec::chrome(major, os)`, `chrome_156_macos()`, `chrome_157_macos()`, `current_stable()`: Built-in Chromium HTTP/3 and QUIC profiles.
- `spec.transport_parameter(id)`, `spec.setting(id)`, `spec.pseudo_headers()`: Read-only inspectors over the wire lists.

### `H3SpecError`

`#[non_exhaustive]` error enum returned when validating or constructing `H3Spec`:

- `H3SpecError::InvalidTransportParameter(u64)`
- `H3SpecError::InvalidSetting(u64)`
- `H3SpecError::DuplicateSetting(u64)`
- `H3SpecError::EmptyPseudoHeaders`

### Transport Parameters and Constants

`h3_spec::transport_param_id` provides all RFC 9000 section 18.2 identifiers (`0x00..=0x10`):
- `ORIGINAL_DESTINATION_CONNECTION_ID` (`0x00`)
- `MAX_IDLE_TIMEOUT` (`0x01`)
- `STATELESS_RESET_TOKEN` (`0x02`)
- `MAX_UDP_PAYLOAD_SIZE` (`0x03`)
- `INITIAL_MAX_DATA` (`0x04`)
- `INITIAL_MAX_STREAM_DATA_BIDI_LOCAL` (`0x05`)
- `INITIAL_MAX_STREAM_DATA_BIDI_REMOTE` (`0x06`)
- `INITIAL_MAX_STREAM_DATA_UNI` (`0x07`)
- `INITIAL_MAX_STREAMS_BIDI` (`0x08`)
- `INITIAL_MAX_STREAMS_UNI` (`0x09`)
- `ACK_DELAY_EXPONENT` (`0x0a`)
- `MAX_ACK_DELAY` (`0x0b`)
- `DISABLE_ACTIVE_MIGRATION` (`0x0c`)
- `PREFERRED_ADDRESS` (`0x0d`)
- `ACTIVE_CONNECTION_ID_LIMIT` (`0x0e`)
- `INITIAL_SOURCE_CONNECTION_ID` (`0x0f`)
- `RETRY_SOURCE_CONNECTION_ID` (`0x10`)

`h3_spec::setting_id` provides RFC 9114 section 7.2.4.1 and extension constants:
- `QPACK_MAX_TABLE_CAPACITY` (`0x01`)
- `MAX_FIELD_SECTION_SIZE` (`0x06`)
- `QPACK_BLOCKED_STREAMS` (`0x07`)
- `ENABLE_CONNECT_PROTOCOL` (`0x08`)
- `H3_DATAGRAM` (`0x33`)

### `TransportParam`

Encapsulates individual QUIC transport parameters encoded during the initial handshake:

```rust
use seleniumbase_rs_stealth::network::spec::h3_spec::TransportParam;

let param = TransportParam { id: 0x01, value: vec![0x80, 0x00, 0x75, 0x30] };
assert_eq!(param.id, 0x01);
```

See [HTTP/3 client & capture](/stealth/api/network/http3) for `Http3Client`, `Http3Pool`, `Http3Options`, `Http3Request`, `Http3Response`, and wire capture parsers.
