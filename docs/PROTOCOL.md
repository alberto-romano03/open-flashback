# Camera protocol (Flashback ONE35 V2 and ONE75)

How the app talks to the camera, byte by byte.

This was worked out only so that owners can use their camera with other programs. It is not an official description and may be wrong for other firmware versions.

**The ONE75** has not been tested. What is said about it here comes from version 1.28.0 of the official app, which treats it like the
ONE35 V2 everywhere except where this page names a difference. "V2 family" means both.

Two links are used at once:

1. **Bluetooth LE**: discovery, authentication, handing over Wi-Fi details.
2. **Wi-Fi / plain HTTP**: listing, downloading and deleting photos.

Tags: **[K]** is known from strings in the official app or firmware and not used here. **[?]** is unknown and must not be guessed.

## 1. Advertising (no connection)

Manufacturer-specific data, company id `0x0C16` (3094). All integers are little-endian.
Offsets are **after** removing the two company-id bytes, which is how WinRT delivers
the data. Payloads under 20 bytes are ignored.

| Offset | Type | Field | Notes |
|---|---|---|---|
| 0–1 | u16 | Model | `309` = ONE35, `310` = ONE35 V2, `373` = ONE75 **[K]** |
| 2–5 | u32 | Serial number | |
| 6–7 | u16 | Variant (body colour) | ONE35 V2: 0–7 have a drawing in the app; higher values use 7. ONE75 **[K]**: 0 = silver, 1 = black |
| 8–11 | u32 | Film type id | Decoded but never shown |
| 12–13 | u16 | Shots remaining | The app's "shot counter" |
| 14 | u8 | Battery and charger | `& 0x7F` = percent (clamped to 100), `& 0x80` = charging |
| 15 | u8 | Flags | `0x08` = shutter wound. The first ONE35 reports it from firmware 0.2.13 on **[K]**. [K]: `0x01` aging test, `0x02` mfg features, `0x04` OTA |
| 16–17 | u16 | Firmware major | |
| 18 | u8 | Firmware minor | |
| 19 | u8 | Firmware patch | |
| 20–21 | u16 | Length of the roll | Only the V2 family, from firmware 0.9.9 on **[K]**. Missing or 0 means unknown |

Invented example:

```
36 01 | 15 CD 5B 07 | 05 00 | 07 00 00 00 | 0C 00 | D7 | 08 | 00 00 | 09 | 06
model   serial        variant film id       shots   bat  flg  fw maj  min  pat
310     123456789     5       7             12      87%+charging, wound, fw 0.9.6
```

A ONE75 with a black body, firmware 0.9.9 and 12 of 27 shots left, also invented:

```
75 01 | 15 CD 5B 07 | 01 00 | 07 00 00 00 | 0C 00 | D7 | 08 | 00 00 | 09 | 09 | 1B 00
model   serial        variant film id       shots   bat  flg  fw maj  min  pat  length
```

Whether the payload sits in the advertisement or the scan response is **[?]**, so the app scans in **active** mode.

## 2. GATT

- Service: `46246f52-c9f2-49a6-821b-d68f02298c97`. On Windows, list all services: asking for this one alone failed with a real camera.
- Characteristic `XXXX` expands to `0000XXXX-0000-1000-8000-00805f9b34fb`.
- **Never pair or bond.** The camera does not support it and drops the link.
- Service and characteristic discovery is uncached; `fb02` reads are uncached.

### Used by the app

| Char | Access | Payload | Purpose |
|---|---|---|---|
| `fb00` | write with response | 16 raw bytes | Owner token. **Must be written first.** |
| `fb23` | write with response | 8-byte LE u64: seconds since 1970 of the local time | Set the clock, see below |
| `fb01` | write with response | 1 byte: `00` none, `01` station, `02` access point | Wi-Fi mode |
| `fb05` | write with response | SSID as UTF-8, no terminator, no length prefix | Network to join (station) or host (AP) |
| `fb06` | write with response | Password as UTF-8, same format | Wi-Fi password |
| `fb04` | write with response | `01` | Start connecting |
| `fb02` | read | See section 4 | Wi-Fi status and camera IP |
| `fb11` | write with response | `01` | Take a photo at once, see section 5 |

### Known but not used

| Char | Payload | Remark |
|---|---|---|
| `fb21` | UTF-8 JSON `{film_type_id, film_type_name, length?}` | Set the film. |
| `fb22` | UTF-8 basename | Delete one frame. Whether the extension is expected is **[?]**. |
| `fbfe` | `01`, write without response | Turn off camera Bluetooth |
| `fb10` | `01` wound, `00` fired | Read or indicate. The app uses the same flag of the advertisement instead. |
| `fb03` | none | **[?]** |

**The clock.** The camera gets the time that a clock on the wall shows, counted as if it were UTC: 19:30:05 on 30 December 2026 is
1798659005, or `BD 5B 35 6B 00 00 00 00`, in every time zone. The official app does this after each connection **[K]**. This app
does it before a transfer, but not for the self-timer, because it would delay the photo. An error changes nothing. That the dates in the
photos are right afterwards has not been checked with a camera yet.

[K] also lists `fb12`, `fb20`, `fb30`, `fb31`, `fbff`.

## 3. Owner token

16 bytes that mean nothing to the camera. It compares them with the ones it has stored. It does not ask a server.

- The app makes 16 random bytes at its first start and uses them for every camera.
- A wrong token makes the camera answer **ATT error `0x08`**.
- A token is a credential. The app never logs it, and the tests use invented ones only.

Seen with a ONE35 V2, firmware 0.9.6, and a separate prototype:

- The camera accepted a random token as its owner, without pairing, and still knew it after a new connection.
- It then refused a different token with `0x08`.
- A complete download over Wi-Fi worked with the random token.
- Without film, or without a roll that locks the owner, the camera took a token without a reset. When exactly it
  locks the owner is **[?]**.

A camera with a locked owner takes another token only after its reset button was pressed briefly.

A short press keeps the photos, and the new owner can download them. A long press also erases the photos. The app warns about
the long press. This comes from the owner of the camera used for development; this app has not confirmed it yet. How long a
long press is, is **[?]**.

A token that an earlier version of this app stored keeps working. This is why the camera of somebody who upgrades needs no reset.

## 4. `fb02` status

```
01 a b c d   connected, camera IPv4 = a.b.c.d      e.g. 01 C0 A8 01 2A = 192.168.1.42
00 rr        not connected, rr = reason             00 00 = still associating (not an error)
```

| Reason | Meaning |
|---|---|
| 0 | Associating |
| 15 | 4-way handshake timeout |
| 200 | Beacon timeout |
| 201 | Network not found |
| 202 | Wrong password |
| 203 | Association failed |
| 204 | Handshake timeout |
| 205 | Connection failed |
| other | Shown as `code N` |

Edge cases as coded: empty data, a state byte other than 0/1, `01` with fewer than 4 address
bytes, a lone `00`, and address `0.0.0.0` all mean "keep polling".

Polling: read, wait 1 s, repeat for up to 30 s. Read errors are tolerated. Any non-zero reason stops at once.

## 5. Session order

```
connect (no pairing)
 fb00  <- token
 fb23  <- local time (an error is ignored)
 fb01  <- 01 station | 02 AP
 fb05  <- SSID
 fb06  <- password
 fb04  <- 01
 fb02  -> poll until IP
 AP mode only: PC joins the camera's Wi-Fi; poll GET /camera for up to 20 s
 GET /camera, /params, /files/, /files/UNPROCESSED_JPG/
 download files one at a time: all DNG, then all JPG, as far as wanted
 write roll.json
 optional, only if every file arrived: DELETE both files of each photo, the DNG first
 POST /terminate  <- also when nothing was deleted, or after an error
 restore the PC's Wi-Fi (AP mode)
disconnect Bluetooth  <- always last
```

**Bluetooth must stay connected for the whole download.** The camera leaves Wi-Fi as soon as it drops.

- AP mode suggests SSID `FlashbackCam`, password `flashbackcam`; both can be edited.
- In AP mode the camera may not report its address in time. It is `192.168.4.1` there.
- How long the camera stays on Wi-Fi while idle is **[?]**.

### Self-timer

This comes from the code of the official app, and it works with a real ONE35 V2.

```
count down without a connection, and watch the "wound" flag of the advertisement
0.7 s before the end:
connect (no pairing)
 fb00  <- token
 fb11  <- 01
disconnect Bluetooth  <- also after an error
```

- The camera knows no delay. It takes the photo when `fb11` arrives, and the app does the waiting. Connecting starts 0.7 s early
  because it takes a moment. If it takes longer, the photo is late by the difference. On a Windows PC,
  connecting and firing took 1.74 to 1.79 s in four tries, so those photos came about a second after zero.
- **ATT error `0x82`** as the answer to `fb11` means that the shutter is not wound.
- After a photo the app ignores the "wound" flag for 2 seconds, because older advertisements may still arrive.
- The V2 family can do it with every firmware (the ONE75 **[K]**), the first ONE35 from 0.2.13 on **[K]**.
- Whether the flash fires, and what `fb11` does with other values, is **[?]**.

## 6. HTTP

`http://<ip>`, port 80, no authentication. The app sends `User-Agent: flashback-open-client`.
Timeouts: connect 5 s, send 5 s, receive 10 s (30 s for file downloads).

| Request | Reply |
|---|---|
| `GET /camera` | JSON: `modelId`, `variantId`, `serialNumber`, `hardwareRevision?`, `firmwareVersion` |
| `GET /params` | JSON: `film_type_id`, `film_type_name`, `length`, `captured_media`, `frame_odometer`, `flash_odometer`. Failure is tolerated. |
| `GET /files/` | Listing, see below. Contains the `.dng` files. The official app expects a `500` here from the ONE35 V2 **[K]**. If JPEGs are wanted too, they are fetched and nothing is deleted. |
| `GET /files/UNPROCESSED_JPG/` | Listing with the `.jpg` files. Failure is tolerated. |
| `GET /files/<name>` and `GET /files/UNPROCESSED_JPG/<name>` | File bytes |
| `DELETE` on either file path | `204` = deleted; `404` = already gone, also success |
| `POST /terminate`, no body | Ends the session. 2.5 s at most, no second attempt, failure is tolerated. |

Numbers may arrive as JSON numbers or strings; both are accepted.

```json
{ "c": { "SN…_00661.dng": { "t": "f", "s": 15997888 }, "UNPROCESSED_JPG": { "t": "d" } } }
```

`t`: `f` file, `d` directory. `s`: size in bytes, optional.

Downloads go to `<name>.part`, then get renamed. Two attempts, 500 ms apart. A DNG is valid if it
starts with `49 49 2A 00` or `4D 4D 00 2A`. A DNG and a JPG belong to the same frame when their
names match without extension, ignoring case.

`POST /terminate` is what the official app sends before it disconnects, always.

### The number of shots left

The camera stores a number of photos (`media`) and a roll length. It advertises the length minus the photos. From
the code of firmware 0.9.6, which comes with the official app:

- `DELETE` lowers the number of photos by one only if the name ends in `.dng`. JPEGs are not counted.
- `PUT /params` and `fb21` change the film and the length. They do not change the number of photos.

Seen on a real camera: three transfers deleted 3, 4 and 2 JPEGs, but not their DNGs. After the next one deleted 4 whole photos,
`captured_media` was 9 and the camera showed 18. The length was 27 all the time.

So the number returns to 27 only when every DNG is gone. Both files of a photo are deleted, whichever was downloaded. The official
app does the same. A DNG without a JPEG is downloaded first with "Only JPEG", because it is the only copy.

[K]: `PUT /params` and firmware upload exist. They are not used here.

## 7. Open questions

1. **Original ONE35 (model 309)**: it seems to use other paths (`/roll`, `/media/<n>`) **[K]**. Not supported.
2. **Colour names** of the variants are unknown. The names of the themes are ours.
3. **JPEG integrity**: the camera sends no checksum. Size and JPEG structure are all that can be checked.
4. **Large rolls**: how the listing of a full roll behaves is **[?]**.
5. **ONE75**: what a long press of its reset button erases, how long its rolls are, whether a double exposure is one file or two, and
   how large its files are, is **[?]**.
