# The program needs nothing else, so the image holds only the program.
FROM scratch
ARG TARGETPLATFORM
COPY $TARGETPLATFORM/ymlio /ymlio
WORKDIR /work
ENTRYPOINT ["/ymlio"]
