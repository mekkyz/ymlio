# For jobs that run inside of the image, as in GitLab. They need a shell, and "apk add git" adds git.
FROM alpine:3.25.1@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e AS alpine
ARG TARGETPLATFORM
COPY $TARGETPLATFORM/confq /usr/local/bin/confq
# a folder with only the link ymlio, the name before version 1.4
COPY old /usr/local/bin/
COPY $TARGETPLATFORM/LICENSE $TARGETPLATFORM/THIRD-PARTY-LICENSES /licenses/
COPY $TARGETPLATFORM/schemas /licenses/schemas
WORKDIR /work

# The image with the name before version 1.4. /ymlio is a file and no link, because people copy it out of the image.
FROM scratch AS old
ARG TARGETPLATFORM
COPY $TARGETPLATFORM/confq /ymlio
COPY $TARGETPLATFORM/LICENSE $TARGETPLATFORM/THIRD-PARTY-LICENSES /licenses/
COPY $TARGETPLATFORM/schemas /licenses/schemas
WORKDIR /work
ENTRYPOINT ["/ymlio"]

# The program needs nothing else, so the image holds only the program and its licences. It is the last one, so it needs no --target.
FROM scratch
ARG TARGETPLATFORM
COPY $TARGETPLATFORM/confq /confq
COPY old /
COPY $TARGETPLATFORM/LICENSE $TARGETPLATFORM/THIRD-PARTY-LICENSES /licenses/
COPY $TARGETPLATFORM/schemas /licenses/schemas
WORKDIR /work
ENTRYPOINT ["/confq"]
