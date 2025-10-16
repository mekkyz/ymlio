# The program needs nothing else, so the image holds only the program and its licences.
FROM scratch
ARG TARGETPLATFORM
COPY $TARGETPLATFORM/ymlio /ymlio
COPY $TARGETPLATFORM/LICENSE /licenses/
COPY $TARGETPLATFORM/schemas /licenses/schemas
WORKDIR /work
ENTRYPOINT ["/ymlio"]
