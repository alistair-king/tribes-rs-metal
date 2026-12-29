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

// Without a size, the one with this number goes. The same is true for buffers.
typedef struct {
    uint32_t id, width, height, unused;
    const uint8_t *pixels;
} SceneImage;
typedef struct {
    uint32_t id, count;
    const SceneVertex *vertices;
} SceneBuffer;

enum { SceneLights = 16 };
// The shader reads this part.
typedef struct {
    float camera[4][4];
    float eye[4], fog[4], sun[4], sunColor[4], ambient[4];
    // Left, top, width and height in pixels.
    float area[4];
    float lights[SceneLights][2][4];
} SceneView;
_Static_assert(sizeof(SceneView) == 672, "View layout");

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
    // Drawn first, white on black, into a picture that the other draws can use.
    const SceneView *shades;
    size_t shadeCount;
    const SceneDraw *shadeDraws;
    size_t shadeDrawCount;
    uint32_t captureMouse, quit;
    SoundFrame sound;
} SceneFrame;

// The number of that picture, and its size.
enum { SceneShades = 0xffffffff, SceneShadeSize = 1024 };

enum { SceneKey, SceneButton, SceneMotion, SceneWheel, SceneText, SceneFocus, SceneMusicEnd, SceneShow, SceneTime, SceneFull, SceneChoice };
// The code of SceneShow, and of SceneTime.
enum { SceneRate, SceneTimes, SceneShown };
enum { SceneProcessor, SceneGraphics };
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
