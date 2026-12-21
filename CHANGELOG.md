# Changelog

## [0.6.0](https://github.com/holomekc/wism/compare/v0.5.0...v0.6.0) (2026-12-21)


### Features

* integration icon and tidier README ([#46](https://github.com/holomekc/wism/issues/46)) ([830830c](https://github.com/holomekc/wism/commit/830830cbd0a1c661c0e4816bd2d21e4dde0be315))

## [0.5.0](https://github.com/holomekc/wism/compare/v0.4.1...v0.5.0) (2026-12-17)


### Features

* report the gateway connection and forward the library's logs ([#44](https://github.com/holomekc/wism/issues/44)) ([9790f44](https://github.com/holomekc/wism/commit/9790f4485a0e959d7ff6e44cc667221178427bcf))

## [0.4.1](https://github.com/holomekc/wism/compare/v0.4.0...v0.4.1) (2026-12-17)


### Bug Fixes

* **tls:** support WOLF Link firmware 5.20 (ECDHE) alongside older firmware ([#42](https://github.com/holomekc/wism/issues/42)) ([525d484](https://github.com/holomekc/wism/commit/525d484247f6c616c806a94878b72ce767d54d4a))

## [0.4.0](https://github.com/holomekc/wism/compare/v0.3.0...v0.4.0) (2026-12-04)


### ⚠ BREAKING CHANGES

* **ha:** option lists (enum sensors and selects) report state keys such as `on`, `auto` or `ready_no_charge_6` instead of the translated texts; automations and templates comparing states with texts must use the keys. The language option is removed: names follow Home Assistant's language, and entries carrying the option are migrated (config entry 1.2). New entities get English entity ids; ids already in the entity registry and unique ids do not change.

### Features

* **ha:** translated entity, state and device names with English entity ids ([#37](https://github.com/holomekc/wism/issues/37)) ([8f24ec3](https://github.com/holomekc/wism/commit/8f24ec35a5903aa2db43a05a6393c7b90dc118b2))

## [0.3.0](https://github.com/holomekc/wism/compare/v0.2.0...v0.3.0) (2026-12-04)


### ⚠ BREAKING CHANGES

* WISM_SETTINGS_SAMPLING_SECS and Gateway.start(settings_sampling=...) are replaced by the three classes.

### Features

* sample important live values in a fast class ([#32](https://github.com/holomekc/wism/issues/32)) ([a701eb0](https://github.com/holomekc/wism/commit/a701eb0068d42a0ed1582996f40f54553a52bace))

## [0.2.0](https://github.com/holomekc/wism/compare/v0.1.0...v0.2.0) (2026-12-04)


### ⚠ BREAKING CHANGES

* `WISM_POLL_SECS` and `Gateway.start(poll_interval=...)` are removed; use `WISM_SETTINGS_SAMPLING_SECS` / `settings_sampling`.

### Features

* **analysis:** burner runs and time-weighted key figures ([3e31fbd](https://github.com/holomekc/wism/commit/3e31fbd82ed59c5f60016a056493ff89319a868b))
* **analysis:** first heating-check rules ([e88fdd6](https://github.com/holomekc/wism/commit/e88fdd6b6529845b20d2879461cb09096c803ab1))
* **analysis:** hygiene checks for heat pumps, switchable rules ([#12](https://github.com/holomekc/wism/issues/12)) ([7ffc438](https://github.com/holomekc/wism/commit/7ffc438101e3ee257f1c3785b5db7e959bba4608))
* **analysis:** legionella checks and a no-warranty notice ([#9](https://github.com/holomekc/wism/issues/9)) ([a23d2b4](https://github.com/holomekc/wism/commit/a23d2b46c0419046a4ab062eef725894279fabdb))
* **analysis:** resolve heating-check roles from the WOLF catalog ([e612554](https://github.com/holomekc/wism/commit/e61255496d26eb36b9d003afd27fcfa531c562a8))
* **bridge:** map WOLF parameters to Home Assistant entities ([f3ee49b](https://github.com/holomekc/wism/commit/f3ee49bb40d0fc35bdb6a6559b315e607ac1b2d6))
* **bridge:** plan entities, reads and writes for detected devices ([cc9dc70](https://github.com/holomekc/wism/commit/cc9dc705179d2c585de5bb7b505e7cb43e3c61ad))
* **bridge:** run the device detection over a gateway ([001051b](https://github.com/holomekc/wism/commit/001051b19344a676d3df3f04aa4a8ba6bacc7dcd))
* **bridge:** serving loop for discovery, values, polls and writes ([b765015](https://github.com/holomekc/wism/commit/b765015b0ba0a7c3e13f83f8bdf2800b9b8469d0))
* **bridge:** supervisor with backoff that never replays commands ([2b4de9e](https://github.com/holomekc/wism/commit/2b4de9e373cae0bc684893b6b27244c609ccfb03))
* **bridge:** track values and publish only real changes ([5520fbb](https://github.com/holomekc/wism/commit/5520fbbbb7c471382a2d2403eb1697815e712aac))
* **bridge:** validate and encode writes against the WOLF data ([91c5b48](https://github.com/holomekc/wism/commit/91c5b48764c3cc580e3178ee84c761023fa94cef))
* **cli:** add probe command for one-shot gateway diagnostics ([afc3f3d](https://github.com/holomekc/wism/commit/afc3f3d097ce58af70f127a13265738710d71efb))
* **core:** cargo workspace and ISM7 frame codec ([696f55d](https://github.com/holomekc/wism/commit/696f55dba55920f0e8dad06496221afcfe2d631d))
* **datagen:** generate the catalog from the official client's data ([bcc022f](https://github.com/holomekc/wism/commit/bcc022ff20adfd30ef489131ad3f8d57e7bb5675))
* **gateway:** plan reads with each telegram read once ([3f5d1c3](https://github.com/holomekc/wism/commit/3f5d1c39fd2d2e8ca765fbcb57de180975189e2d))
* **gateway:** reconnect policy that protects the gateway ([48290c7](https://github.com/holomekc/wism/commit/48290c789140d35c4af93019d8c0b90d2c137e1a))
* **gateway:** session with serialized requests, keep-alive and clean close ([af020cd](https://github.com/holomekc/wism/commit/af020cd81dc58fb24b6d26b9a2ddff45980712f0))
* **gateway:** TLS transport for ISM7 and WOLF Link gateways ([d201baf](https://github.com/holomekc/wism/commit/d201baff12d8ef12e7711a294997e0b15a131400))
* **gateway:** verify the gateway certificate by default ([#28](https://github.com/holomekc/wism/issues/28)) ([a0ea452](https://github.com/holomekc/wism/commit/a0ea45248f12b67f97a3bf3e02bbdb2a4fdad0e2))
* **ha:** native Home Assistant integration ([#6](https://github.com/holomekc/wism/issues/6)) ([1ae5de0](https://github.com/holomekc/wism/commit/1ae5de0f41267b67b6e84dc63f70a6f83382e61d))
* images for 32-bit Raspberry Pi and an edge tag from main ([#2](https://github.com/holomekc/wism/issues/2)) ([e1b7252](https://github.com/holomekc/wism/commit/e1b7252689ad825bec3d1d67c6869f230b5b2b7c))
* init project ([bcded7b](https://github.com/holomekc/wism/commit/bcded7b4ecad90164b56547a3ec44fe2aa8fe1b4))
* **model:** build the installation topology (detection phase C) ([23d3aaa](https://github.com/holomekc/wism/commit/23d3aaa06d41e72096ce8387603efe4c5e8a8363))
* **model:** cache telegram words to assemble multi-telegram values ([c3684e2](https://github.com/holomekc/wism/commit/c3684e22e9b4d51d4e189da8dae8513e06758a85))
* **model:** catalog of the WOLF data set ([5ca5d32](https://github.com/holomekc/wism/commit/5ca5d32d3ad578e983291bf21774174543c3e939))
* **model:** condition environment over the topology ([fe71185](https://github.com/holomekc/wism/commit/fe7118579c994d8aba1f82d0f77d130e7728cf1c))
* **model:** identify bus devices and preflight reads (detection phases A and B) ([f5d4ff5](https://github.com/holomekc/wism/commit/f5d4ff52b9eac459f3d8e6f28ca07fce9a949ffa))
* **model:** list all catalog converters ([0fb2e63](https://github.com/holomekc/wism/commit/0fb2e63632e0389f4f6eb3f2ecdeb9d9b82b22f8))
* **model:** parse and evaluate visibility conditions ([79572a0](https://github.com/holomekc/wism/commit/79572a0fb6d7f9b2c5a4ca169b0a3094691824bb))
* **model:** preload reads and parameter selection (detection phase D) ([2b62a6e](https://github.com/holomekc/wism/commit/2b62a6e9780b2c6aec1be9b20eba5ee21d12000b))
* **model:** value converters matching the official client ([b913e48](https://github.com/holomekc/wism/commit/b913e4899bd7ac4c2db259302084ed48f8d1b99c))
* **model:** writable where any installer menu allows editing ([#5](https://github.com/holomekc/wism/issues/5)) ([f518b4c](https://github.com/holomekc/wism/commit/f518b4cb995099c4571acc7541ed514be1d51c45))
* **mqtt:** broker connection with last will and command intake ([fc06de0](https://github.com/holomekc/wism/commit/fc06de07969a8d1b4815a3cd696df2a51d1dc974))
* **mqtt:** remove vanished entities from discovery, display precision ([#8](https://github.com/holomekc/wism/issues/8)) ([d6a9600](https://github.com/holomekc/wism/commit/d6a96001763712cbb5aaf750e0e921b949bb1f2a))
* **mqtt:** topic schema and Home Assistant device discovery ([c567885](https://github.com/holomekc/wism/commit/c567885a2d85a971ec03ff8327728c3e7f93a199))
* **proto:** message types, logon and system config ([4100a8a](https://github.com/holomekc/wism/commit/4100a8a1df4acaa09b4d72c61f84977bb31af97e))
* **proto:** send and parse service numbers (snr) ([c506a17](https://github.com/holomekc/wism/commit/c506a1767f3decd8a7770203e2a8a1828e0b3b35))
* **proto:** telegram bundles and keep-alive ([8143eee](https://github.com/holomekc/wism/commit/8143eee038747a5494050cdc65d38e53f3bb544e))
* **py:** Gateway API for the Home Assistant integration ([#10](https://github.com/holomekc/wism/issues/10)) ([7e58928](https://github.com/holomekc/wism/commit/7e58928006d4c37e100d7f7cecd5be1360755c6e))
* **py:** Home Assistant integration design and PyO3 spike ([#3](https://github.com/holomekc/wism/issues/3)) ([a709aac](https://github.com/holomekc/wism/commit/a709aac05e0465dc209535a8f91954ec70d5b60f))
* ship catalog and client certificate, build Python wheels ([#4](https://github.com/holomekc/wism/issues/4)) ([f36ac62](https://github.com/holomekc/wism/commit/f36ac62b30ac790ece0cfb4947bb256076c8e96f))
* subscribe every value instead of polling ([#29](https://github.com/holomekc/wism/issues/29)) ([b9d8a6b](https://github.com/holomekc/wism/commit/b9d8a6b2c54c6107c39153c57b1d45d300d4fde3))
* wism run and wism detect ([270e801](https://github.com/holomekc/wism/commit/270e801539d39dc97e60edc00e2b306c2a3b39b5))


### Bug Fixes

* **analysis:** address review findings on roles ([ed33f2b](https://github.com/holomekc/wism/commit/ed33f2b4784d3bd6ec1620791de7b9ff3ab4196b))
* **bridge:** address review findings on serving, values and writes ([26bf8e7](https://github.com/holomekc/wism/commit/26bf8e7e48f759dae2fa68141a7876d24a73861f))
* **ci:** put the PyPI job back where it belongs and lint workflows ([#33](https://github.com/holomekc/wism/issues/33)) ([d2f433a](https://github.com/holomekc/wism/commit/d2f433ac5c0631e2e5d499ce499b6cdac3bba2fe))
* close the gateway cleanly on shutdown during startup, and check write acks ([2b7248a](https://github.com/holomekc/wism/commit/2b7248a9e76f90713ffe8942e7e9cbf7bcb33054))
* **datagen:** keep the official client's converter semantics ([df2b294](https://github.com/holomekc/wism/commit/df2b29425a21b6f069c2bda3f38540fd963af83c))
* **gateway:** close dropped sessions, cancel-safe requests, non-blocking push delivery ([#17](https://github.com/holomekc/wism/issues/17)) ([e0a36f1](https://github.com/holomekc/wism/commit/e0a36f1c27ddb0601247bb4fea7796fe7b0aabb6))
* **gateway:** close waits until the gateway has closed its side ([#13](https://github.com/holomekc/wism/issues/13)) ([4713b54](https://github.com/holomekc/wism/commit/4713b540e6952c116ca3b3a379dac50fde37c4f5))
* **gateway:** read multi-telegram values with one entry per telegram ([b99f381](https://github.com/holomekc/wism/commit/b99f38195f810170d4fc6c370a414aec81f211c4))
* **gateway:** read RC2-40 encrypted PKCS[#12](https://github.com/holomekc/wism/issues/12) client certificates ([118dc2e](https://github.com/holomekc/wism/commit/118dc2e719c8090c1d13016b89259a79051581bf))
* **gateway:** session close and shutdown nits from review ([#22](https://github.com/holomekc/wism/issues/22)) ([774d726](https://github.com/holomekc/wism/commit/774d726fb2d18dacf6ddff1164687f9897dc6cdb))
* **model:** evaluate writability on the reference the installer sees ([f4a4115](https://github.com/holomekc/wism/commit/f4a411500b3e2f172ebf0453e3cfa726b40dfa49))
* **model:** merge virtual devices created twice like the official client ([c8a4cdc](https://github.com/holomekc/wism/commit/c8a4cdcd6184f6b7df953c60dad05f43bbb19571))
* **model:** reject values that do not fit instead of wrapping ([e9d5e4a](https://github.com/holomekc/wism/commit/e9d5e4a8229a35769a30001b31f2f910baace41e))
* **mqtt:** count the first detection of a new inventory ([#26](https://github.com/holomekc/wism/issues/26)) ([382c874](https://github.com/holomekc/wism/commit/382c874d7f2d78ba21b0e6912a20d0eb084506b5))
* **proto:** address review findings ([b5c8905](https://github.com/holomekc/wism/commit/b5c89054a5e7727c4c723b62afc3099955059134))
* show values the device does not have as unknown ([#27](https://github.com/holomekc/wism/issues/27)) ([c53b478](https://github.com/holomekc/wism/commit/c53b478396a3289fb2b643625af27c7657f8b8e1))


### Performance Improvements

* load the catalog with one language only ([#30](https://github.com/holomekc/wism/issues/30)) ([54ea975](https://github.com/holomekc/wism/commit/54ea975e894f65ffd30f5fb906fe5e910721fcfc))
