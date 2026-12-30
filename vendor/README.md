# Vendored dependencies

## mdns-sd 0.21.7

Upstream publishes only one DNS-SD subtype per service. Google Play Services finds
receivers by the subtype of each Cast app id, so all of them must be answered.

`mdns-sd.patch` (from castaway, MIT) adds this. To update, unpack the new release here,
run `patch -p1 -d vendor/mdns-sd < vendor/mdns-sd.patch`, and remove the `[[example]]`
and `[[test]]` entries from its `Cargo.toml`.
