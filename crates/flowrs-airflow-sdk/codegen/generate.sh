#!/usr/bin/env bash
# Regenerate the Airflow REST API clients from the OpenAPI documents that each
# Airflow release publishes.
#
# Requires the generator: cargo install openapi-to-rust --version 0.26.0 --locked
#
# Usage: codegen/generate.sh            regenerate every version
#        codegen/generate.sh --check    fail if the committed code is stale
set -euo pipefail
cd "$(dirname "$0")"

GENERATOR_VERSION="0.26.0"
# module  Airflow tag  path of the OpenAPI document in apache/airflow at that tag
VERSIONS=(
  "v2_11 2.11.2 airflow/api_connexion/openapi/v1.yaml"
  "v3_0 3.0.6 airflow-core/src/airflow/api_fastapi/core_api/openapi/v2-rest-api-generated.yaml"
  "v3_1 3.1.8 airflow-core/src/airflow/api_fastapi/core_api/openapi/v2-rest-api-generated.yaml"
  "v3_2 3.2.2 airflow-core/src/airflow/api_fastapi/core_api/openapi/v2-rest-api-generated.yaml"
  "v3_3 3.3.2 airflow-core/src/airflow/api_fastapi/core_api/openapi/v2-rest-api-generated.yaml"
  "v3_4 3.4.1 airflow-core/src/airflow/api_fastapi/core_api/openapi/v2-rest-api-generated.yaml"
)

installed="$(openapi-to-rust --version | awk '{print $2}')"
if [ "$installed" != "$GENERATOR_VERSION" ]; then
  echo "openapi-to-rust $GENERATOR_VERSION is required, found $installed" >&2
  exit 1
fi

mkdir -p specs
for entry in "${VERSIONS[@]}"; do
  read -r module tag path <<<"$entry"
  spec="specs/airflow-$tag.yaml"
  if [ ! -s "$spec" ]; then
    curl -fsSL -o "$spec" "https://raw.githubusercontent.com/apache/airflow/$tag/$path"
  fi
  config="specs/$module.toml"
  sed -e "s|@SPEC@|airflow-$tag.yaml|" -e "s|@MODULE@|$module|g" config.toml.in >"$config"
  openapi-to-rust generate --config "$config" "$@"
done
