cmake_minimum_required(VERSION 3.18)
project(step_transfer_check LANGUAGES CXX)

# An external test reader. Cadio's Rust workspace has no OCCT dependency.
find_path(occt_headers STEPControl_Reader.hxx PATH_SUFFIXES opencascade REQUIRED)
find_library(step_reader NAMES TKDESTEP TKSTEP REQUIRED)
add_executable(check-step-transfer check.cpp)
target_compile_features(check-step-transfer PRIVATE cxx_std_17)
target_include_directories(check-step-transfer PRIVATE "${occt_headers}")
target_link_libraries(check-step-transfer PRIVATE "${step_reader}")
foreach(toolkit TKXSBase TKTopAlgo TKBRep TKG3d TKMath TKernel)
    find_library(${toolkit}_library NAMES ${toolkit} REQUIRED)
    target_link_libraries(check-step-transfer PRIVATE "${${toolkit}_library}")
endforeach()
