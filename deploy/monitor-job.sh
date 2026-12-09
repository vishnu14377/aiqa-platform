#!/usr/bin/env bash
# Run `aiqa monitor` on a schedule as a Cloud Run job (grades recent production answers, alerts on drops).
# Usage: PROJECT=my-proj REGION=us-central1 IMAGE=.../aiqa BUCKET=my-aiqa-reports SA=aiqa-runner@my-proj.iam.gserviceaccount.com \
#        SCHEDULE="0 * * * *" ./deploy/monitor-job.sh
set -euo pipefail
: "${PROJECT:?}" "${REGION:?}" "${IMAGE:?}" "${BUCKET:?}" "${SA:?}"
JOB=${JOB:-aiqa-monitor}
gcloud run jobs deploy "$JOB" --project "$PROJECT" --region "$REGION" --image "$IMAGE" \
  --args="-c,/work/qa.yaml,monitor" --service-account "$SA" --max-retries 0 --task-timeout 30m \
  --add-volume name=reports,type=cloud-storage,bucket="$BUCKET" --add-volume-mount volume=reports,mount-path=/work \
  --set-secrets ANTHROPIC_API_KEY=anthropic-api-key:latest,AIQA_WEBHOOK_URL=aiqa-webhook-url:latest
gcloud scheduler jobs create http "${JOB}-schedule" --project "$PROJECT" --location "$REGION" \
  --schedule "${SCHEDULE:-0 * * * *}" --http-method POST \
  --uri "https://run.googleapis.com/v2/projects/${PROJECT}/locations/${REGION}/jobs/${JOB}:run" \
  --oauth-service-account-email "$SA"
echo "Scheduled $JOB (${SCHEDULE:-hourly}). The scheduler's service account needs roles/run.invoker on the job."
