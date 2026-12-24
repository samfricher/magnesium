#!/bin/sh
exec sh "$(dirname "$0")/gate.sh" --fast "$@"
