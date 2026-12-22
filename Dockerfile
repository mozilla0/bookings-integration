FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

# Ohne Shell und Paketverwaltung, als Benutzer ohne Rechte
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/bookings-integration /usr/local/bin/bookings-integration
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/bookings-integration"]
