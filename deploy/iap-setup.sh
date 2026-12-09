#!/usr/bin/env bash
# Host the aiqa dashboard on Cloud Run behind Identity-Aware Proxy: people sign in with their company
# Google account, and aiqa maps each email to a role (access: in qa.yaml).
# Usage: PROJECT=my-proj REGION=us-central1 IMAGE=us-central1-docker.pkg.dev/my-proj/aiqa/aiqa \
#        BUCKET=my-aiqa-reports USERS="alice@acme.com bob@acme.com" ./deploy/iap-setup.sh
# Steps follow https://cloud.google.com/run/docs/securing/identity-aware-proxy-cloud-run
set -euo pipefail
: "${PROJECT:?}" "${REGION:?}" "${IMAGE:?}" "${BUCKET:?}"
SERVICE=${SERVICE:-aiqa-dashboard}
NUMBER=$(gcloud projects describe "$PROJECT" --format='value(projectNumber)')

gcloud run deploy "$SERVICE" --project "$PROJECT" --region "$REGION" --image "$IMAGE" \
  --args="serve,--host,0.0.0.0" --no-allow-unauthenticated --iap \
  --add-volume name=reports,type=cloud-storage,bucket="$BUCKET" --add-volume-mount volume=reports,mount-path=/work

# IAP calls the service as its own service agent
gcloud run services add-iam-policy-binding "$SERVICE" --project "$PROJECT" --region "$REGION" \
  --member="serviceAccount:service-${NUMBER}@gcp-sa-iap.iam.gserviceaccount.com" --role=roles/run.invoker

# who may reach the sign-in page at all (aiqa's own roles then decide viewer / reviewer / admin)
for u in ${USERS:-}; do
  gcloud iap web add-iam-policy-binding --project "$PROJECT" --region "$REGION" --resource-type=cloud-run \
    --service="$SERVICE" --member="user:$u" --role=roles/iap.httpsResourceAccessor
done

cat <<MSG
Done. Put this in the qa.yaml the dashboard reads (in the bucket):
  access:
    mode: iap
    iap_audience: /projects/${NUMBER}/locations/${REGION}/services/${SERVICE}
    roles: {admin: [...], reviewer: [...], viewer: ["domain:your-company.com"]}
MSG
