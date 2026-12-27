/*
 * atlas.h: the C interface of the Atlas Engine for the scripts of a game.
 *
 * Made from the table of engine calls by `atlas-ci regen`: do not edit it.
 *
 * A module is a library with the scripts of a game, in C or in any language that can make one.
 * It exports one function, atlas_native_module_entry, which gets the table of the engine and
 * fills in a description: the scripts, their functions, and the numbers of the components each
 * one works on. The engine then calls the function of a script once a tick for each batch of
 * entities that have those components.
 *
 * What holds everywhere:
 * - A text is UTF-8 with its length in bytes. It needs no zero at the end.
 * - A real number is a double, but for a column that asks for a float.
 * - Every function answers a status: ATLAS_OK, or one below zero. What it would have written is
 *   then as it was, and last_error has the words.
 * - A pointer the engine gives is good while the function that got it runs, and no longer.
 * - No C++ exception and no panic may leave a function of a module: the engine cannot catch it,
 *   and the program ends. Catch it inside, and fail the row.
 * - A function of a module may change how the processor rounds or drops small numbers. The engine
 *   runs with its own setting: it puts that back after each function and during each call.
 * - A structure that begins with `size` can grow at its end. The others (AtlasStr, AtlasValue,
 *   AtlasLeaf, AtlasComponent) stay as they are until ATLAS_ABI_MAJOR changes.
 * - The engine opens a library once. A new build needs a new file name to be loaded.
 *
 * It is C11, and C++17 can include it. Only 64-bit machines are supported.
 */
#ifndef ATLAS_H
#define ATLAS_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

