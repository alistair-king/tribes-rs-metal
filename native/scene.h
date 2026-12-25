// What Rust hands over for one picture. The layouts match src/engine/draw.rs.
#include <stddef.h>
#include <stdint.h>
#include "sound.h"

typedef struct {
    float position[3], normal[3], uv[2], light[2];
    uint8_t color[4];
} SceneVertex;
_Static_assert(sizeof(SceneVertex) == 44, "Vertex layout");

typedef struct {
    // Buffer 0 holds the vertices that came with this picture.
    uint32_t buffer, first, count, texture, light, mode, blend, view;
    float color[4];
    float place[3][4];
    // Left, top, right and bottom in pixels. All zero for the whole view.
    float clip[4];
} SceneDraw;
_Static_assert(sizeof(SceneDraw) == 112, "Draw layout");

typedef struct {
    uint32_t id, width, height, unused;
    const uint8_t *pixels;
} SceneImage;
typedef struct {
    uint32_t id, count;
    const SceneVertex *vertices;
} SceneBuffer;

// The shader reads this part.
typedef struct {
    float camera[4][4];
    float eye[4], fog[4], sun[4], sunColor[4], ambient[4];
    // Left, top, width and height in pixels.
    float area[4];
} SceneView;

typedef struct {
    // The first one fills the window. Later ones are in front of earlier ones.
    const SceneView *views;
    size_t viewCount;
    const SceneImage *images;
    size_t imageCount;
    const SceneBuffer *buffers;
    size_t bufferCount;
    const SceneVertex *vertices;
    size_t vertexCount;
    const SceneDraw *draws;
    size_t drawCount;
    uint32_t captureMouse, quit;
    SoundFrame sound;
} SceneFrame;

enum { SceneKey, SceneButton, SceneMotion, SceneWheel, SceneText, SceneFocus, SceneMusicEnd };
typedef struct {
    // For keys the Mac's key code, for text a character.
    uint32_t kind, code, down, modifiers;
    float x, y;
} SceneEvent;

typedef struct {
    void *context;
    void (*event)(void *, const SceneEvent *);
    // Seconds since the last picture, then width and height in pixels.
    const SceneFrame *(*frame)(void *, double, float, float);
} SceneGame;
