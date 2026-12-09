.PHONY: build-ru run build-run

BUILD_DIR ?= build/qt
QT_PREFIX ?= /opt/homebrew
RUST_PROFILE ?= debug
JOBS ?= 4

build-ru:
	cmake -S . -B "$(BUILD_DIR)" -DCMAKE_PREFIX_PATH="$(QT_PREFIX)" -DRUST_PROFILE="$(RUST_PROFILE)" -DCMAKE_OSX_DEPLOYMENT_TARGET=12.0
	cmake --build "$(BUILD_DIR)" --parallel "$(JOBS)"

run:
	@test -x "$(BUILD_DIR)/Mohr Frame.app/Contents/MacOS/Mohr Frame" || { echo "Сначала выполните make build-ru"; exit 1; }
	open "$(BUILD_DIR)/Mohr Frame.app"

build-run: build-ru run
