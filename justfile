build:
    CARGO_BUILD_JOBS=1 cargo build --release
test:
    CARGO_BUILD_JOBS=1 cargo test
run:
    KB_ROOT=./knowledge cargo run --release
