# Container for running aiqa in Cloud Build, Cloud Run jobs, GKE or any CI.
FROM python:3.12-slim
RUN useradd --create-home aiqa
WORKDIR /app
COPY pyproject.toml README.md ./
COPY aiqa ./aiqa
RUN pip install --no-cache-dir ".[gcp]"
USER aiqa
WORKDIR /work
ENTRYPOINT ["aiqa"]
CMD ["--help"]
