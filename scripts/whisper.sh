#!/bin/zsh
# Build whisper.cpp's command line program for the Mac, so Chausar can write down speech on this computer.
#
#   scripts/whisper.sh            fetch the pinned source if it is missing (2.1 MB), then build
#
# Puts tools-local/whisper/{whisper-cli,LICENSE,SOURCE.txt}. Needs Apple's command line tools only, no
# cmake. The project publishes no ready Mac program. It runs on the processor with Apple's Accelerate:
# Chausar runs it confined, where the graphics chip is out of reach, and the base model is quick enough.
set -euo pipefail
cd "${0:A:h}/.."
TAG=v1.9.6
COMMIT=96ec4d9823e9d0211944172da35f9f29134af990
URL=https://github.com/ggml-org/whisper.cpp.git
SRC=tools-local/whisper-src OUT=tools-local/whisper
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "This builds on a Mac with Apple silicon only."; exit 1 }

if [ ! -d $SRC/.git ]; then
  # Only the parts the program needs; git checks every file against the commit.
  GIT_TERMINAL_PROMPT=0 git clone -q --filter=blob:none --no-checkout --depth 1 --branch $TAG $URL $SRC
  git -C $SRC sparse-checkout set --no-cone /LICENSE /AUTHORS /include/ '/src/*.cpp' '/src/*.h' /src/aneforge/whisper-aneforge.h /ggml/include/ \
    '/ggml/src/*.c' '/ggml/src/*.cpp' '/ggml/src/*.h' '!/ggml/src/*/' /ggml/src/ggml-cpu/ /ggml/src/ggml-blas/ \
    /examples/cli/ '/examples/*.h' '/examples/*.cpp' /examples/stb_vorbis.c
fi
git -C $SRC checkout -q $COMMIT
[ "$(git -C $SRC rev-parse HEAD)" = $COMMIT ] && [ -z "$(git -C $SRC status --porcelain)" ] ||
  { echo "The source in $SRC is not the pinned one."; exit 1 }

B=$(mktemp -d) ; trap 'rm -rf $B' EXIT
# The project's own build writes this file from a template.
printf '#pragma once\n#define GGML_VERSION "1.0.0"\n#define GGML_COMMIT "%s"\n' ${COMMIT[1,8]} > $B/ggml-version.h
G=$SRC/ggml/src
# A part that loads whatever library an environment variable names stays out; whisper.cpp goes on without it.
cat > $B/no-aneforge.cpp <<T
#include "aneforge/whisper-aneforge.h"
struct whisper_aneforge_context * whisper_aneforge_init(const char *) { return nullptr; }
void whisper_aneforge_encode(struct whisper_aneforge_context *, int64_t, int64_t, const float *, float *) {}
void whisper_aneforge_free(struct whisper_aneforge_context *) {}
T
flags=(-O3 -DNDEBUG -mcpu=apple-m1 -mmacosx-version-min=12.0 -D_DARWIN_C_SOURCE -D_XOPEN_SOURCE=600
  -DGGML_SCHED_MAX_COPIES=4 -DWHISPER_VERSION='"'${TAG#v}'"'
  -DGGML_USE_CPU -DGGML_USE_BLAS -DGGML_USE_ACCELERATE -DGGML_BLAS_USE_ACCELERATE -DACCELERATE_NEW_LAPACK
  -DACCELERATE_LAPACK_ILP64 -DGGML_USE_LLAMAFILE -DGGML_USE_CPU_REPACK
  -ffile-prefix-map=$PWD/$SRC=whisper.cpp -ffile-prefix-map=$SRC=whisper.cpp
  -I$B -I$SRC/include -I$SRC/src -I$SRC/ggml/include -I$G -w)
files=($G/{ggml,ggml-alloc,ggml-quants}.c
  $G/{ggml,ggml-backend,ggml-backend-dl,ggml-backend-meta,ggml-backend-reg,ggml-opt,ggml-threading,gguf}.cpp
  $G/ggml-cpu/{ggml-cpu,quants}.c $G/ggml-cpu/arch/arm/quants.c
  $G/ggml-cpu/{ggml-cpu,repack,hbm,traits,binary-ops,unary-ops,vec,ops}.cpp $G/ggml-cpu/arch/arm/repack.cpp
  $G/ggml-cpu/{amx/amx,amx/mmq,tiled/tiled,tiled/tiled-kernel,llamafile/sgemm}.cpp $G/ggml-blas/ggml-blas.cpp
  $SRC/src/whisper.cpp $B/no-aneforge.cpp $SRC/examples/{common,common-ggml,common-whisper,grammar-parser}.cpp $SRC/examples/cli/cli.cpp)
one() {
  local std=-std=c++17; [[ $1 == *.c ]] && std=-std=c11
  # Two folders have a common.h, so each part sees its own only.
  local own=-I$G/ggml-cpu; [[ $1 == */examples/* ]] && own=-I$SRC/examples
  clang $std $flags $own -c $1 -o $B/${1//\//_}.o
}
n=0 failed= pids=()
all() { for p in $pids; do wait $p || failed=1; done; pids=(); return 0 }
for f in $files; do
  one $f & pids+=($!)
  (( ++n % ${JOBS:-6} == 0 )) && all
done
all
[ -z "$failed" ] || { echo "The program could not be built."; exit 1 }
mkdir -p $OUT
clang++ -mmacosx-version-min=12.0 -Wl,-dead_strip -o $OUT/whisper-cli.new $B/*.o -framework Accelerate -framework Foundation
strip -x $OUT/whisper-cli.new
codesign -f -s - $OUT/whisper-cli.new 2>/dev/null
mv $OUT/whisper-cli.new $OUT/whisper-cli
cp $SRC/LICENSE $OUT/LICENSE
cat > $OUT/SOURCE.txt <<T
whisper.cpp ${TAG#v}, MIT licence, $URL at $COMMIT.
Built by scripts/whisper.sh: processor and Apple's Accelerate, no graphics chip.
T
ls -l $OUT/whisper-cli
