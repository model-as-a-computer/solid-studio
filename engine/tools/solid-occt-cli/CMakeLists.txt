cmake_minimum_required(VERSION 3.16)
project(solid-occt-cli LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(OCCT_ROOT "/opt/homebrew/opt/opencascade" CACHE PATH "Open CASCADE prefix")

include_directories(SYSTEM "${OCCT_ROOT}/include/opencascade")
link_directories("${OCCT_ROOT}/lib")

add_executable(solid-occt-cli main.cpp)

target_link_libraries(solid-occt-cli PRIVATE
    TKDESTEP
    TKDESTL
    TKDE
    TKXCAF
    TKCAF
    TKLCAF
    TKCDF
    TKXSBase
    TKFillet
    TKOffset
    TKBO
    TKBool
    TKPrim
    TKMesh
    TKShHealing
    TKTopAlgo
    TKGeomAlgo
    TKBRep
    TKGeomBase
    TKG3d
    TKG2d
    TKMath
    TKernel
)

set_target_properties(solid-occt-cli PROPERTIES
    BUILD_RPATH "${OCCT_ROOT}/lib"
    INSTALL_RPATH "${OCCT_ROOT}/lib"
)
