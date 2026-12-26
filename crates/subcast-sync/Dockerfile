# Build from the folder with the workspace Cargo.toml:
#   docker build -f crates/subcast-sync/Dockerfile -t subcast-sync .
FROM rust:1-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p subcast-sync

FROM debian:trixie-slim
COPY --from=build /src/target/release/subcast-sync /usr/local/bin/
RUN useradd --uid 10001 subcast && install -d -o subcast /data
USER subcast
ENV SUBCAST_SYNC_DATA=/data
VOLUME /data
EXPOSE 8090
HEALTHCHECK CMD ["subcast-sync", "health"]
CMD ["subcast-sync"]
