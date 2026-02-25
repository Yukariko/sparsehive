# sparsehive

AI 에이전트 세션 매니저. git worktree + sparse-checkout으로 파일 단위 격리 환경을 제공한다.

## 빌드

### macOS (네이티브)

```sh
cargo build --release
```

### Linux x86_64 크로스 컴파일 (macOS에서)

Homebrew `musl-cross`를 사용한다.

```sh
brew install filosottile/musl-cross/musl-cross
rustup target add x86_64-unknown-linux-musl
```

`.cargo/config.toml`에 링커를 설정한다:

```toml
[target.x86_64-unknown-linux-musl]
linker = "x86_64-linux-musl-gcc"
```

빌드 시 `RUSTC`를 명시적으로 지정해야 한다. Homebrew로 Rust를 설치한 경우 `rustc`가 Homebrew 경로(`/opt/homebrew/bin/rustc`)로 먼저 잡히면서 rustup의 nightly sysroot를 찾지 못하는 문제가 발생한다.

```sh
RUSTC=$(rustup which rustc) cargo build --release --target x86_64-unknown-linux-musl
```

출력: `target/x86_64-unknown-linux-musl/release/sparsehive` (정적 링크 바이너리)
