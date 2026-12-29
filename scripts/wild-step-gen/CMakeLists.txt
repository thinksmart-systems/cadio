cmake_minimum_required(VERSION 3.18)
project(wild_step_gen LANGUAGES CXX)

# Standalone clean-provenance generator for the 50-case Wild STEP benchmark corpus.
# Cadio's Rust workspace has zero OCCT dependency; this tool is an independent external
# generator used to produce deterministic real-world STEP AP203/AP214/AP242 payloads.
find_path(occt_headers STEPControl_Writer.hxx PATH_SUFFIXES opencascade REQUIRED)
find_library(step_de NAMES TKDESTEP TKSTEP REQUIRED)

add_executable(wild-step-gen generate.cpp)
target_compile_features(wild-step-gen PRIVATE cxx_std_17)
target_include_directories(wild-step-gen PRIVATE "${occt_headers}")
target_link_libraries(wild-step-gen PRIVATE "${step_de}")

foreach(toolkit
    TKXCAF TKLCAF TKCAF TKCDF
    TKXSBase TKShHealing
    TKFillet TKOffset TKFeat TKBO TKBool TKPrim
    TKTopAlgo TKBRep TKGeomAlgo TKGeomBase TKG3d TKG2d TKMath TKernel)
    find_library(${toolkit}_library NAMES ${toolkit} REQUIRED)
    target_link_libraries(wild-step-gen PRIVATE "${${toolkit}_library}")
endforeach()
