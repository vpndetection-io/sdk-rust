# Changelog

What each release changed for you, newest first. Each line is a commit's summary, linked to its full description and diff. Releases before 5.2.3 are described by their release commits.

## 7.4.2 - 2027-01-01

### Fixes

- Reject an empty list of block conditions when building the middleware ([`0be545f`](https://github.com/vpndetection-io/sdk-rust/commit/0be545ff61f920f8b0e45f4db5d99a2a127c16f6))
- Stop polling when the next wait reaches the device code deadline ([`9154493`](https://github.com/vpndetection-io/sdk-rust/commit/9154493dedefe12bdc5c646b1db5e28e6f9f7503))
- Reject an array where an API answer calls for an object ([`51bca8d`](https://github.com/vpndetection-io/sdk-rust/commit/51bca8d50169cf080371d50fcef1372b0c398e93))
- Recognize 11 more crawler signatures when allow_bots is on ([`ecd13fd`](https://github.com/vpndetection-io/sdk-rust/commit/ecd13fd61e228651c11bad1253b935c4d5ee3180))

## 7.4.1 - 2026-12-29

### Fixes

- Refuse a base URL with an unencoded @ past its host ([`8abf6b5`](https://github.com/vpndetection-io/sdk-rust/commit/8abf6b516e0339ee9f4ee1608927099c7b7726d5))
- Middleware: read an address a proxy wrote with its port ([`6995e46`](https://github.com/vpndetection-io/sdk-rust/commit/6995e46e3e828cda6459dcd58298bd2f91eb38d4))
- Middleware: recognize three more crawlers ([`cb21e53`](https://github.com/vpndetection-io/sdk-rust/commit/cb21e53960875f7d0fc98c72cbf5a78d8a7492b2))

## 7.4.0 - 2026-12-28

### Breaking changes

- A `ProxyDetail` written out member by member, or destructured without `..`, no longer compiles until it names the new `r#match` ([`d6e7c34`](https://github.com/vpndetection-io/sdk-rust/commit/d6e7c3405cd11acad6030ff77ba48bd2117dc388))

### Features

- Read how a residential or mobile proxy matched: address or block ([`d6e7c34`](https://github.com/vpndetection-io/sdk-rust/commit/d6e7c3405cd11acad6030ff77ba48bd2117dc388))

### Fixes

- Keep over-long batch lines from failing the addresses sent with them ([`e0ca106`](https://github.com/vpndetection-io/sdk-rust/commit/e0ca106a7ff41f6ef293a8065daa0de1135ff632))
- Send the API key, not a login in the base URL, when both are set ([`f87f264`](https://github.com/vpndetection-io/sdk-rust/commit/f87f2648f3e639fd601940736989d923e4a0e0f2))
- Never hand back a download link that is no whole http(s) URL ([`ef7228e`](https://github.com/vpndetection-io/sdk-rust/commit/ef7228eaba359341ee36f380352f1a837a04d9d4))
- Middleware: recognize five more crawlers ([`3feda5a`](https://github.com/vpndetection-io/sdk-rust/commit/3feda5a7a02d0aae8b1fc6f1199c8d3e86435e8c))

## 7.3.2 - 2026-12-27

### Fixes

- Middleware: say when a lookup's 404 means the base URL is wrong ([`33ab91a`](https://github.com/vpndetection-io/sdk-rust/commit/33ab91a43a88763d38cbfe4b26c7cbf62fd1b938))
- Keep a batch entry's error from repeating the address it was asked about ([`edf7f88`](https://github.com/vpndetection-io/sdk-rust/commit/edf7f88d70a7e712fd513fdd5b059a1c2128c43b))
- Keep a login written into the base URL out of what the client prints ([`c66f08f`](https://github.com/vpndetection-io/sdk-rust/commit/c66f08fc62e6ad862ce5019076a0d248957fe435))
- Send a base URL's login in place of the API key, not beside it ([`fc5856a`](https://github.com/vpndetection-io/sdk-rust/commit/fc5856af1d67bbb631b5e7535645c9cf161fb955))
- Refuse a null in a database answer as one the client cannot read ([`e306297`](https://github.com/vpndetection-io/sdk-rust/commit/e306297c4771acfa481b12d1c024ad2a5b642533))
- Middleware: recognize 4 more crawlers ([`83009e9`](https://github.com/vpndetection-io/sdk-rust/commit/83009e9a4c489b3223b9d5f20dda3e61ad131dba))

## 7.3.1 - 2026-12-26

### Fixes

- Refuse a null inside a detail object as an answer the client cannot read ([`927ec9a`](https://github.com/vpndetection-io/sdk-rust/commit/927ec9a54ebd9769911adc893a05c1600d53fccc))
- Middleware: ignore an any-of entry that names nothing ([`f55285f`](https://github.com/vpndetection-io/sdk-rust/commit/f55285f139cf054c7f3b25dcd06202c533cd286d))
- Middleware: recognize 8 more crawlers ([`5a7a6f7`](https://github.com/vpndetection-io/sdk-rust/commit/5a7a6f7c393def6b4c1ce8833b94acf8bf23ce3b))

## 7.3.0 - 2026-12-25

### Fixes

- Refuse text that is no IP address in lookup, with nothing sent ([`d5d8d92`](https://github.com/vpndetection-io/sdk-rust/commit/d5d8d925a42eee2eb887450acabcf62e55223233))
- Keep tokens and the device code out of printed values ([`e159b4a`](https://github.com/vpndetection-io/sdk-rust/commit/e159b4ab7314a3c27226ae3637d75c38ceb719ca))
- Keep a printed client from listing the addresses it looked up ([`24af129`](https://github.com/vpndetection-io/sdk-rust/commit/24af1296c7e47b5092eaaa6c79699d9671842344))
- Refuse a null flag or detail object as an answer the client cannot read ([`7e705b2`](https://github.com/vpndetection-io/sdk-rust/commit/7e705b25a1540d31113bceba980b0fd56dc01c27))
- Treat an empty download Location as a server error, retried ([`b6c330a`](https://github.com/vpndetection-io/sdk-rust/commit/b6c330a4469d213b197f4b5be0b4db1aa8581942))
- Middleware: recognize 7 more crawlers ([`bcb0a2b`](https://github.com/vpndetection-io/sdk-rust/commit/bcb0a2b8936c2cbc6822cab5b12cded8d6329290))

## 7.2.0 - 2026-12-24

### Features

- Middleware: log a failed lookup, so a wrong or revoked key is no longer silent ([`153f8f6`](https://github.com/vpndetection-io/sdk-rust/commit/153f8f6dd2762e17c581da0d85b2676ad83146fa))
- Middleware: warn once when built with no API key ([`0352655`](https://github.com/vpndetection-io/sdk-rust/commit/03526552fed578125e72404cf793d6475489ec69))

### Fixes

- Keep a download link out of a network error's text ([`a03a0d4`](https://github.com/vpndetection-io/sdk-rust/commit/a03a0d42ea95a2f844f0b1fc4dba2379b5486bb6))
- Keep the API key out of a printed client builder ([`aeb5472`](https://github.com/vpndetection-io/sdk-rust/commit/aeb54725ae82dd59b16a3794d648cdf4a7b86ed8))
- Middleware: report a paid member missing inside vpn, location and the other objects ([`3d29cdc`](https://github.com/vpndetection-io/sdk-rust/commit/3d29cdc33fa02119662a026b1f264be77aac3968))
- Middleware: refuse a bound written as a nested condition ([`26c930d`](https://github.com/vpndetection-io/sdk-rust/commit/26c930dcc4485283f2dbf9d49bf33c431ba02bc3))
- Refuse a null is_vpn or AS type as an answer the client cannot read ([`00d5cb5`](https://github.com/vpndetection-io/sdk-rust/commit/00d5cb56f287f0d4c9535b8ff1831f70532ba2ee))
- Send an API key holding characters past ASCII as UTF-8 ([`c057f2a`](https://github.com/vpndetection-io/sdk-rust/commit/c057f2a9b4d1f8b876fa956080cbe17fdf4dd338))
- Say that a build without TLS cannot make an https request ([`ffb68f3`](https://github.com/vpndetection-io/sdk-rust/commit/ffb68f384a28ff2e8e563598c33f364b55d7dbce))
- Middleware: name the crate once when a block condition is refused ([`f180e19`](https://github.com/vpndetection-io/sdk-rust/commit/f180e199996381e7d1c03f315ff8afd06fd513e8))
- Middleware: the warning of a non-public client address points at ip_selector alone ([`0887f56`](https://github.com/vpndetection-io/sdk-rust/commit/0887f5656ba8fd6e5881cbbd548eef556b2ef47b))
- Middleware: allow_bots sends the User-Agent of 8 more named crawlers ([`34c6b13`](https://github.com/vpndetection-io/sdk-rust/commit/34c6b13cd983799b65e2b47ffacd794eaed3ee78))
- Spec 2026.12.23: the API's descriptions reworded ([`ca7f517`](https://github.com/vpndetection-io/sdk-rust/commit/ca7f517126cf370710a197d5ff46cfd8a2306f98))

## 7.1.4 - 2026-12-23

### Fixes

- Middleware: allow_bots sends at most the 1024 bytes of an agent the API reads ([`cee195b`](https://github.com/vpndetection-io/sdk-rust/commit/cee195b49d8453e8366ccf599fe252f324d34cfb))
- Middleware: allow_bots remembers only a public address ([`453168a`](https://github.com/vpndetection-io/sdk-rust/commit/453168a28b1521e7059b0929471657444bd42648))
- Require moka 0.12.16, past a double free in crossbeam-channel ([`8022177`](https://github.com/vpndetection-io/sdk-rust/commit/80221770c871f60d6b9fb7ed958f56e5b0f5e874))
- Require url 2.5.9 and bytes 1.11.1, past their advisories ([`8975f68`](https://github.com/vpndetection-io/sdk-rust/commit/8975f681f0e8fb9847dc6152cafb1f39ad00c494))
- Require rustls 0.23.46 and rustls-webpki 0.103.16, past their advisories ([`85fa93a`](https://github.com/vpndetection-io/sdk-rust/commit/85fa93a08efd252ff5e07d0b43cdba3e0d2eb827))
- Spec 2026.12.22.2: a spent quota, in place of an allowance ([`3d342a4`](https://github.com/vpndetection-io/sdk-rust/commit/3d342a4ac754d5c73120f45867edbcc6eaa5e16b))
- Middleware: allow_bots sends the User-Agent of 14 more named crawlers ([`009d9de`](https://github.com/vpndetection-io/sdk-rust/commit/009d9de190055916f2046d699732d9a5b1977bdd))

## 7.1.3 - 2026-12-22

### Fixes

- Middleware: keep no crawler agent for a non-public address ([`3f40948`](https://github.com/vpndetection-io/sdk-rust/commit/3f409487018b2037bac446f4eff83acf28da3c9b))
- Spec 2026.12.22: the ISP proxy confidence levels reworded ([`4183c22`](https://github.com/vpndetection-io/sdk-rust/commit/4183c22f222e2f4b58d7f38d36426f8737c86965))
- Middleware: warn once of a client address that is not public ([`7fcb7ea`](https://github.com/vpndetection-io/sdk-rust/commit/7fcb7ea45d412c977c0100ab5a772ada3eef1bec))
- Answer a zoned bogon such as fe80::1%eth0 locally ([`5acf284`](https://github.com/vpndetection-io/sdk-rust/commit/5acf28406e3cca05a61781187cfc6dfff1f7b059))
- Crawler terms: six more bots ([`70f8708`](https://github.com/vpndetection-io/sdk-rust/commit/70f870861812098d6026e67011a9025fd9713e68))
- Crawler terms: six more bots ([`233dd58`](https://github.com/vpndetection-io/sdk-rust/commit/233dd581e072a2c98e0640a7fe19ea40a18cc113))
- Crawler terms: seven more bots ([`0d4acd4`](https://github.com/vpndetection-io/sdk-rust/commit/0d4acd4f1e90ac5dedc4f326fdcd3b215d529760))
- Crawler terms: Adyen and AlertSite ([`fa50cb6`](https://github.com/vpndetection-io/sdk-rust/commit/fa50cb64f8b8aac5baac2e357d77da7eb73dc05a))

## 7.1.2 - 2026-12-17

### Fixes

- Require serde_json 1.0.157, past three of its advisories ([`c01e043`](https://github.com/vpndetection-io/sdk-rust/commit/c01e04309e7944de94c7e16faf353eab47202b34))
- Cache: one entry for every spelling of an IPv6 address ([`b72f7e6`](https://github.com/vpndetection-io/sdk-rust/commit/b72f7e68135e75a1e71d2c2dbb577cf55af431cd))
- Capped answer: say the organization's quota is used up ([`5d22afa`](https://github.com/vpndetection-io/sdk-rust/commit/5d22afa81d4f4a6ec38294dad684c0c9bcde86cc))
- Spec 2026.12.14.3: a paid plan answers its own fields ([`2b4e310`](https://github.com/vpndetection-io/sdk-rust/commit/2b4e3103eddac91e33b9768787388c4368fbfe42))
- Spec 2026.12.14: an ISP proxy's medium confidence names no confirmed seller ([`e705bfd`](https://github.com/vpndetection-io/sdk-rust/commit/e705bfd0dee3f0f4728a3c595b7949ab49ca146e))
- Crawler terms: four more bots ([`44e373f`](https://github.com/vpndetection-io/sdk-rust/commit/44e373f71a82c8a9d7d386538213a15d003617a1))
- Crawler terms: nine more bots ([`d7c6c31`](https://github.com/vpndetection-io/sdk-rust/commit/d7c6c3197b671955d987a9498cb9df756315008c))
- Crawler terms: daum/ and www.deadlinkchecker.com ([`4415b4d`](https://github.com/vpndetection-io/sdk-rust/commit/4415b4d62db8f643039bb2c7727ef41bce4978ad))
- Middleware: allow_bots sends the agents of 5 more crawlers ([`e43c849`](https://github.com/vpndetection-io/sdk-rust/commit/e43c8498295dc35e0d212ee4a0ca9c4b77c55ec3))
- Middleware: allow_bots sends the agents of 4 more crawlers ([`78ab162`](https://github.com/vpndetection-io/sdk-rust/commit/78ab16246f60051e17b4f8ca779af82b387b4f08))
- Middleware: allow_bots sends the agents of 7 more crawlers ([`a7ad9bc`](https://github.com/vpndetection-io/sdk-rust/commit/a7ad9bc2b625c2adf032876808e2f5bd99ff634e))
- Middleware: allow_bots sends the agents of 9 more crawlers ([`299d057`](https://github.com/vpndetection-io/sdk-rust/commit/299d0574b3d458641c612ed198b5fc76a7ec6951))
- Middleware: allow_bots sends the agents of 5 more crawlers ([`e65a887`](https://github.com/vpndetection-io/sdk-rust/commit/e65a887a1126db2981f70b370c1a72b1d140b5dd))

## 7.1.1 - 2026-12-09

### Fixes

- Middleware: a misspelled bound operator in a JSON policy is reported as a missing member ([`6d91f7d`](https://github.com/vpndetection-io/sdk-rust/commit/6d91f7db8a970fd01f90ce474dd3892391256fe2))
- Middleware: an optional detail member the answer leaves out is no plan gap ([`a949224`](https://github.com/vpndetection-io/sdk-rust/commit/a94922428d1bd384c49d7202b83f1e4d61ca2507))
- Middleware: a block condition holding a NaN is refused when it is built ([`59425e5`](https://github.com/vpndetection-io/sdk-rust/commit/59425e52008688de1f27aea16e3f4e0fc0e19d63))
- Middleware: allow_bots sends the agents of 5 more crawlers ([`e545d3d`](https://github.com/vpndetection-io/sdk-rust/commit/e545d3d3d91e1ac5c5ffafe63eb71a2f5150c629))
- Spec 2026.12.06: a public proxy flag turns false 90 days after the last sighting ([`41f9edd`](https://github.com/vpndetection-io/sdk-rust/commit/41f9edd9d5433de6f8970f78a8f3f26bc261c783))
- Middleware: allow_bots sends the agents of 36 more crawlers ([`267e510`](https://github.com/vpndetection-io/sdk-rust/commit/267e5107b82c3659f98bea3c0d728b931f08132c))
- Spec 2026.12.05.2: a proxy flag turns false 90 days after the last sighting ([`f6724cc`](https://github.com/vpndetection-io/sdk-rust/commit/f6724ccace533e6a6201122142940fc6f9077673))

## 7.1.0 - 2026-12-05

### Features

- ISP Proxy IP: is_ispproxy and ispproxy on every answer ([`9e5525f`](https://github.com/vpndetection-io/sdk-rust/commit/9e5525ff25b79e9829bd02ebed8a2ff300e596aa))
- Middleware: log a spent quota (429 quota_exceeded) once a minute ([`066f612`](https://github.com/vpndetection-io/sdk-rust/commit/066f612e4eadcd8419fd0fb8aff079c2d33417b7))

## 7.0.0 - 2026-11-29

### Breaking changes

- Raise quota_exceeded on an answer with cap_reached true ([`fc31c5e`](https://github.com/vpndetection-io/sdk-rust/commit/fc31c5ef4644d64aa5520b431cf1b05b2e129c20))
- Middleware: a capped lookup is a failed lookup, logged as an error once a minute ([`3aa0c17`](https://github.com/vpndetection-io/sdk-rust/commit/3aa0c17d6ced9cfef55fd55e435b940d8bb4cf54))
- Re-pin the spec to 2026.11.29: no trial_expired, no vpn.method, is_vpn and asn.type are options ([`4f569e1`](https://github.com/vpndetection-io/sdk-rust/commit/4f569e12af91b54e0fac21cd9317b426f92f40c4))

## 6.8.0 - 2026-11-29

### Features

- Read an answer without is_vpn: a free key past the day's full answers gets none ([`774e4d2`](https://github.com/vpndetection-io/sdk-rust/commit/774e4d27efc5e401d6923c1aad457d33654f03e1))

## 6.7.1 - 2026-11-28

### Fixes

- Middleware: a bogon's answer reports no missing member ([`8e1f069`](https://github.com/vpndetection-io/sdk-rust/commit/8e1f06925f5067edcc843538b19d9adcb2dcb4d2))
- Re-pin the spec to 2026.11.27 ([`21c6188`](https://github.com/vpndetection-io/sdk-rust/commit/21c6188d6b204fb8559f5d83fb9dbe841c9d9f1c))

## 6.7.0 - 2026-11-27

### Features

- Read a keyless answer without the network's type ([`ead00dc`](https://github.com/vpndetection-io/sdk-rust/commit/ead00dcda8303c11f6048d8f59dcfe0a997a9295))

## 6.6.1 - 2026-11-26

### Fixes

- Middleware: a condition on the verdict is no plan gap for a request that sent no agent ([`19d837c`](https://github.com/vpndetection-io/sdk-rust/commit/19d837cfe71bb8976090768af9821881bdef7ee2))

## 6.6.0 - 2026-11-26

### Features

- Middleware: allow_bots sends only a crawler's User-Agent, at most four an address ([`7efe4a5`](https://github.com/vpndetection-io/sdk-rust/commit/7efe4a5680c0ac5738f3685ac66b492113794e63))

## 6.5.1 - 2026-11-25

### Fixes

- README: one paid plan, Data; the entitlement example names it ([`1d7fad8`](https://github.com/vpndetection-io/sdk-rust/commit/1d7fad8691cf8f0415ea3db8da2aa73883ae7a80))
- Docs: the entitlement plan's example key and name are the Data plan's ([`27382fe`](https://github.com/vpndetection-io/sdk-rust/commit/27382fe4b6e6818fdf7d9a7c69ee5fe7a20d508d))
- Spec 2026.11.25: doc comments name a paid plan, the entitlement example the Data plan ([`e9ce4a4`](https://github.com/vpndetection-io/sdk-rust/commit/e9ce4a40e3b13a12df62452e2ff5dc486fb12317))

## 6.5.0 - 2026-11-24

### Fixes

- Middleware: a condition on a list member matches any element ([`5133f2d`](https://github.com/vpndetection-io/sdk-rust/commit/5133f2d85e8f46704ba42d114532c3ae01b77d1e))

## 6.4.0 - 2026-11-24

### Features

- Send a request's user agent with a lookup, a batch or my_ip, and read its verdict ([`7cd1da0`](https://github.com/vpndetection-io/sdk-rust/commit/7cd1da044fb29320424a02e79612ebda335844b5))
- Middleware: allow_bots lets a verified crawler through ([`0c96296`](https://github.com/vpndetection-io/sdk-rust/commit/0c96296d6d8945445288009bfd424d27c8caff5e))

### Fixes

- Re-pin the spec to 2026.11.23, and refuse a detail's day that is not a date ([`d98e3b4`](https://github.com/vpndetection-io/sdk-rust/commit/d98e3b4294041c922498007c7bb34a3d335b69b5))

## 6.3.1 - 2026-11-23

### Fixes

- Require futures-util 0.3.31, past RUSTSEC-2020-0062 ([`63393f0`](https://github.com/vpndetection-io/sdk-rust/commit/63393f0a40b774ea3043ba6c2484f348d91fc10a))

## 6.3.0 - 2026-11-22

### Features

- Re-pin the spec to 2026.11.22: is_bot and bot, and the AS's country and RPKI status required ([`f888b71`](https://github.com/vpndetection-io/sdk-rust/commit/f888b714bd8051690f9d8578ae47dee167bc31c2))
- Read whether a bot uses an address, and whose: is_bot and bot ([`e4b687f`](https://github.com/vpndetection-io/sdk-rust/commit/e4b687f50d69ef24bac31a3735b46456585d8815))

### Fixes

- Refuse an answer without the AS's country or RPKI status, as the API always sends them ([`ef26652`](https://github.com/vpndetection-io/sdk-rust/commit/ef26652e9167c75c9f5b7ce01495ade60ff60f60))

## 6.2.0 - 2026-11-20

### Features

- Read the network, service, company and abuse members of an answer ([`63af7cd`](https://github.com/vpndetection-io/sdk-rust/commit/63af7cda728241924a2830bcd195f31184f01fc1))

### Fixes

- Cache a spent trial's or a reached cap's answer for a minute at most ([`409fc74`](https://github.com/vpndetection-io/sdk-rust/commit/409fc741e9be69f24744b0b1af047b5403b6d017))

## 6.1.1 - 2026-11-19

### Fixes

- Re-pin the spec to 2026.11.18: a key over plain HTTP is refused ([`0f6daa1`](https://github.com/vpndetection-io/sdk-rust/commit/0f6daa191f99cc57ba574bd28969277236a319c9))

## 6.1.0 - 2026-11-18

### Features

- Read cap_reached past a paid plan's overage cap, and re-pin the spec ([`67490c9`](https://github.com/vpndetection-io/sdk-rust/commit/67490c9922196485bcdc1cf631bece7c2594c43a))

## 6.0.0 - 2026-11-16

### Breaking changes

- Hand back a vocabulary value this release was not built with ([`8aa241e`](https://github.com/vpndetection-io/sdk-rust/commit/8aa241e9ff6311d7e2311625f46b712dcd04d6fa))

## 5.14.0 - 2026-11-16

### Features

- Read the plan's name, what to show beside the key you compare ([`4166cf0`](https://github.com/vpndetection-io/sdk-rust/commit/4166cf0c7e3f0a9c3020779d7b9717bf62e0b655))

### Fixes

- Re-pin the spec to 2026.11.15: Asn.asn is an i64, so any AS number reads ([`511d9eb`](https://github.com/vpndetection-io/sdk-rust/commit/511d9eb5e2e4173f8bcaeac1d82232d7ddc0751e))

## 5.13.0 - 2026-11-14

### Features

- Re-pin the spec to 2026.11.14: is_bogon on every answer, and provider_name beside each provider ([`c82d663`](https://github.com/vpndetection-io/sdk-rust/commit/c82d6632e7d0fa4c5b46f5bbf5f350fc713bee23))

### Fixes

- Re-pin the spec to 2026.11.12: plainer words on the 401 and the batch rate limit ([`4134f37`](https://github.com/vpndetection-io/sdk-rust/commit/4134f37be74d46a216a168e83f88f4f6f9ad6e6b))
- Say that a batch request of one address is answered as its lookup ([`686dd4e`](https://github.com/vpndetection-io/sdk-rust/commit/686dd4e35721d1367024c6ab0a03bb113c3dc5b6))

## 5.12.1 - 2026-11-11

### Fixes

- Say the free plan's daily trial and Unlimited, the free plan, and re-pin the spec ([`159b055`](https://github.com/vpndetection-io/sdk-rust/commit/159b0553fe7d2edd6a7d37d31e4129a3a1adb21f))

## 5.12.0 - 2026-11-11

### Features

- Add trial_expired for a trial key's answers, and re-pin the spec ([`cc6ac39`](https://github.com/vpndetection-io/sdk-rust/commit/cc6ac3912034777c2d9951192c9a263307befa09))

## 5.11.2 - 2026-11-11

### Fixes

- Name the Unlimited tier and its terms, and re-pin the spec ([`fb2b3a0`](https://github.com/vpndetection-io/sdk-rust/commit/fb2b3a07a1913afaa9891ba58883a476b455ec9e))

## 5.11.1 - 2026-11-11

### Fixes

- Re-pin the spec's 2026.11.11 rebuild: plainer words on lookups without a key ([`8b6b5ad`](https://github.com/vpndetection-io/sdk-rust/commit/8b6b5ad0ce03dd55319af1583b5cde972bcbebc2))

## 5.11.0 - 2026-11-11

### Features

- Re-pin the spec to 2026.11.11: a lookup without a key answers more ([`398872b`](https://github.com/vpndetection-io/sdk-rust/commit/398872baa237fec7ddb39a14ad320e9f83c91437))

## 5.10.0 - 2026-11-07

### Features

- Download the build a database.updated webhook names ([`aedb8fb`](https://github.com/vpndetection-io/sdk-rust/commit/aedb8fb470717f519015b03301bb368dde23d0ea))

### Fixes

- Re-pin the spec to 2026.11.05: the download's build parameter ([`b898c4c`](https://github.com/vpndetection-io/sdk-rust/commit/b898c4c518d9f388fca8dc133b4101f734d1e57c))

## 5.9.6 - 2026-11-04

### Fixes

- Fail only the address of a batch entry the answer cannot read ([`438f74f`](https://github.com/vpndetection-io/sdk-rust/commit/438f74f408ff3dd87e721082ae0868dae95d97b6))

## 5.9.5 - 2026-11-02

### Fixes

- Refuse a metadata sample row that is not a JSON object ([`4ba521e`](https://github.com/vpndetection-io/sdk-rust/commit/4ba521e6842420e5bf09dbd00e6e21f76c910f32))

## 5.9.4 - 2026-10-30

### Fixes

- Read a lowercase t or z in a date-time ([`061528c`](https://github.com/vpndetection-io/sdk-rust/commit/061528c8e118fcda8f4543a3d1616e2cc12c6423))

## 5.9.3 - 2026-10-26

### Fixes

- Re-pin the spec to 2026.10.25: Retry-After on myip's 429 ([`426e7c7`](https://github.com/vpndetection-io/sdk-rust/commit/426e7c72621009f42c117c95fa2e1a835f7c4246))

## 5.9.2 - 2026-10-24

### Fixes

- Require tokio 1.53.3, past RUSTSEC-2026-0386 ([`df4da53`](https://github.com/vpndetection-io/sdk-rust/commit/df4da5396c2d649327e71b603e5d53b8f7ddc592))

## 5.9.1 - 2026-10-23

### Fixes

- Read a date only in RFC 3339's form, never chrono's relaxed one ([`97fb2dd`](https://github.com/vpndetection-io/sdk-rust/commit/97fb2dd29f1d596efd79c0c7794b2415d70e42c6))
- Read a Retry-After date in RFC 9110's three forms alone, in GMT ([`c257a2e`](https://github.com/vpndetection-io/sdk-rust/commit/c257a2e391293a40ab288ead0420ff3863bf056f))
- Trim the API key, and refuse one holding a control character at build ([`48032cd`](https://github.com/vpndetection-io/sdk-rust/commit/48032cdfebbc56974de22e4d266bca5cad85345c))
- Read the rc beside an empty error message ([`f4ff4d3`](https://github.com/vpndetection-io/sdk-rust/commit/f4ff4d300ff8bb93a25da550055b8d16a3054881))
- Pass the registry token and the API key by name, never on a command line ([`00aef1b`](https://github.com/vpndetection-io/sdk-rust/commit/00aef1bf89d2e22ae28bc01b81b222a0358d39d6))
- Integration: hold the resolved crate to the checksum the index publishes ([`919dca6`](https://github.com/vpndetection-io/sdk-rust/commit/919dca6ec01edb830a7913c79a8fd008089bbc2b))

## 5.9.0 - 2026-10-21

### Features

- Add oauth().register, for RFC 7591 dynamic client registration ([`e31ec84`](https://github.com/vpndetection-io/sdk-rust/commit/e31ec84eaccaadb1d439d7d3859516f40078fb30))

## 5.8.0 - 2026-10-20

### Features

- Re-pin the spec to 2026.10.20: location and asn on every keyed lookup ([`af7637f`](https://github.com/vpndetection-io/sdk-rust/commit/af7637f8f2e2dc8a5311ae230d7afc27200ef964))

## 5.7.0 - 2026-10-19

### Features

- Re-pin the spec to 2026.10.19: num_ports and num_proxies in the pubproxy detail ([`be9bdd4`](https://github.com/vpndetection-io/sdk-rust/commit/be9bdd4db03b20f08da5f541488aa92a38c8b850))

## 5.6.0 - 2026-10-18

### Features

- Re-pin the spec to 2026.10.18: is_pubproxy and the pubproxy detail ([`5a955ae`](https://github.com/vpndetection-io/sdk-rust/commit/5a955ae0120ee305db3d706fb2c6c5f8ec060750))

## 5.5.0 - 2026-10-17

### Features

- Re-pin the spec to 2026.10.16: dynamic client registration ([`d7341e9`](https://github.com/vpndetection-io/sdk-rust/commit/d7341e9832ce82450fba334e37586d4629ab25d3))

### Fixes

- Build beside reqwest 0.13.2 and newer ([`f513263`](https://github.com/vpndetection-io/sdk-rust/commit/f513263e32c2ceb1115a1643e5a949df68d5a8b8))

## 5.4.3 - 2026-10-16

### Fixes

- Re-pin the spec to 2026.10.15: descriptions in US spelling ([`07f521e`](https://github.com/vpndetection-io/sdk-rust/commit/07f521e51db3ebd00ab20e6e5ea9640cda89b18c))

## 5.4.2 - 2026-10-10

### Fixes

- Re-pin the spec to 2026.10.09: rotating a key needs apikeys.reveal ([`28af34c`](https://github.com/vpndetection-io/sdk-rust/commit/28af34cdc4c3cf7e537420c0a5a5320b98f1416b))

## 5.4.1 - 2026-10-09

### Fixes

- Retry an unreadable download link answer, as a server_error ([`d6d9bf3`](https://github.com/vpndetection-io/sdk-rust/commit/d6d9bf3eafd6085eb2e12388249e74aeb67d9c7f))
- Read a Retry-After as digits or an HTTP date in any of its three forms ([`2617dc3`](https://github.com/vpndetection-io/sdk-rust/commit/2617dc39f0181092cd5c4d124b7eeadd9c64d00c))

## 5.4.0 - 2026-10-05

### Features

- Add the authorization code sign-in, with PKCE ([`88b1ee8`](https://github.com/vpndetection-io/sdk-rust/commit/88b1ee8793ea5a9f5c39833774f63ffe1b98cd04))

## 5.3.4 - 2026-10-04

### Fixes

- Re-pin the spec to 2026.10.03: metadata needs no license ([`9f72575`](https://github.com/vpndetection-io/sdk-rust/commit/9f725755b71553fc518d59f343e3eb9d2e0383e9))

## 5.3.3 - 2026-10-02

### Fixes

- Raise the tokio and chrono floors past their advisories ([`b13753c`](https://github.com/vpndetection-io/sdk-rust/commit/b13753cedc664d957f64eed5693eb21273e457e2))

## 5.3.2 - 2026-09-29

### Fixes

- Recognize 26 more reserved ranges as bogons, as the API does ([`4095178`](https://github.com/vpndetection-io/sdk-rust/commit/4095178735b8651e447fbda5da22f3b5e92d4041))

## 5.3.1 - 2026-09-28

### Fixes

- Judge an IPv4-mapped address as the IPv4 address it carries ([`6ca0469`](https://github.com/vpndetection-io/sdk-rust/commit/6ca0469ea5edd4cca9c25c9ec25e52562b7218f0))

## 5.3.0 - 2026-09-27

### Features

- Re-pin the spec to 2026.09.26, adding client_id_metadata_document_supported ([`31074be`](https://github.com/vpndetection-io/sdk-rust/commit/31074be840a3462796adc716dc389df62b9f03cb))

## 5.2.4 - 2026-09-26

### Fixes

- Fail download_bytes on a length no process can hold, never abort ([`3a58e87`](https://github.com/vpndetection-io/sdk-rust/commit/3a58e87ed15c17e70c1286bd0cc12b9fa43780cf))

## 5.2.3 - 2026-09-25

### Fixes

- Share one request per address, bound every server-set wait ([`b5137ea`](https://github.com/vpndetection-io/sdk-rust/commit/b5137ea3f26a66b8e706c9eddc41eadf2ecea413))
