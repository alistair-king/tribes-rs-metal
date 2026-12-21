// Borrowed for the duration of show_terrain, like the simulation callback.
typedef struct {
    const char *name, *armour, *omitted;
    uint32_t ammo[11], baseAmmo[11], allowsRepair, packKind;
    const char *packName;
    uint32_t pack[2];
} LoadoutInfo;

// Temporary station testing UI until the original inventory interface is supported.
@interface LoadoutPanel : NSView
@property const LoadoutInfo *items;
@property NSInteger firstOrder, count, cursor, active, queued;
@property BOOL repair, directCTF;
@end

@implementation LoadoutPanel
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)p { return nil; }
- (void)drawRect:(NSRect)dirty {
    if (!_count) return;
    NSString *packKey=_directCTF ? @"R" : @"5";
    CGFloat scale=MIN(1,MIN(self.bounds.size.width/740,self.bounds.size.height/480));
    NSAffineTransform *transform=[NSAffineTransform transform];
    [transform translateXBy:NSMidX(self.bounds)-350*scale yBy:NSMidY(self.bounds)-214*scale];
    [transform scaleBy:scale];
    [transform concat];
    NSColor *blue=[NSColor colorWithRed:0.30 green:0.87 blue:1 alpha:1];
    NSColor *muted=[NSColor colorWithRed:0.61 green:0.72 blue:0.79 alpha:1];
    NSColor *white=NSColor.whiteColor;
    NSColor *ink=[NSColor colorWithRed:0.02 green:0.07 blue:0.12 alpha:0.97];
    void (^box)(CGFloat,CGFloat,CGFloat,CGFloat,NSColor *)=^(CGFloat x,CGFloat y,CGFloat w,CGFloat h,NSColor *color){
        [color setFill];
        NSRectFillUsingOperation(NSMakeRect(x,y,w,h),NSCompositingOperationSourceOver);
    };
    void (^label)(NSString *,CGFloat,CGFloat,CGFloat,NSColor *)=^(NSString *text,CGFloat x,CGFloat y,CGFloat size,NSColor *color){
        [text drawAtPoint:NSMakePoint(x,y) withAttributes:@{
            NSFontAttributeName:[NSFont monospacedSystemFontOfSize:size weight:NSFontWeightSemibold],
            NSForegroundColorAttributeName:color}];
    };
    box(0,0,700,428,ink);
    box(0,0,700,3,blue);
    label(@"INVENTORY   /   FAVOURITES",24,19,17,blue);
    label([NSString stringWithFormat:@"%02ld  /  %02ld",(long)(_cursor-_firstOrder)+1,(long)_count],587,20,14,muted);
    box(24,54,652,1,[muted colorWithAlphaComponent:0.4]);
    NSInteger end=_firstOrder+_count;
    NSInteger first=MAX(_firstOrder,MIN(_cursor-4,end-9));
    for (NSInteger i=first;i<MIN(first+9,end);i++) {
        CGFloat y=67+(i-first)*33;
        BOOL selected=i==_cursor;
        if (selected) box(16,y,314,31,blue);
        label([NSString stringWithFormat:@"%02ld",(long)(i-_firstOrder)+1],26,y+7,13,selected?ink:muted);
        label(@(_items[i].name),58,y+7,13,selected?ink:white);
        if (i==_active || i==_queued) label(i==_active?@"ON":@"NEXT",284,y+8,11,selected?ink:blue);
    }
    box(344,70,1,290,[muted colorWithAlphaComponent:0.25]);
    const LoadoutInfo *item=&_items[_cursor];
    label([@(item->armour) uppercaseString],366,70,21,white);
    label(@"WEAPON",366,111,12,blue);
    label(@"AMMO",629,111,12,blue);
    if (item->ammo[10]) label(@"L   Targeting laser",366,93,12,blue);
    const uint32_t *ammo=_repair ? item->baseAmmo : item->ammo;
    NSArray *names=@[@"Spinfusor",@"Chaingun",@"Grenade launcher",@"Fusion mortar",@"Plasma rifle",@"Blaster",@"Laser rifle",@"ELF projector",@"Shocklance",@"Missile launcher"];
    for (int i=0;i<10;i++){
        BOOL carried=ammo[i]>0;
        CGFloat y=126+i*11.5;
        NSColor *color=carried?white:[muted colorWithAlphaComponent:0.55];
        label(_directCTF ? names[i] : i==9 ? @"K  Missile launcher" : [NSString stringWithFormat:@"%d  %@",i==8?0:i>=4?i+2:i+1,names[i]],366,y,12,color);
        label(ammo[i]==UINT32_MAX?@"∞":carried?[NSString stringWithFormat:@"%3u",ammo[i]]:@"  –",629,y,12,color);
    }
    if (!_cursor) label(@"5  Toggle repair gun",366,242,14,white);
    else if (item->allowsRepair) label(_repair ? @"5  Restore favourite pack" : @"5  Swap in Repair Pack",366,242,14,white);
    if (_repair) label(@"Repair Pack   /   Repair gun",366,263,13,blue);
    else if (item->packKind==EnergyPack) label(@"Energy Pack   /   Passive recharge",366,263,13,blue);
    else if (item->packKind==AmmoPack) label(@"Ammunition Pack   /   Extra ammo",366,263,13,blue);
    else if (item->packKind==SatchelPack) label([NSString stringWithFormat:@"Satchel charge   /   %@ to deploy or detonate",packKey],366,263,13,blue);
    else if (item->packKind==InventoryPack) label([NSString stringWithFormat:@"Inventory Station   /   %@ to deploy",packKey],366,263,13,blue);
    else if (item->packKind==PulsePack) label([NSString stringWithFormat:@"Pulse Sensor Pack   /   %@ to deploy",packKey],366,263,13,blue);
    else if (item->packKind==MotionPack) label([NSString stringWithFormat:@"Motion Sensor Pack   /   %@ to deploy",packKey],366,263,13,blue);
    else if (item->packKind==JammerPack) label([NSString stringWithFormat:@"Sensor Jammer Pack   /   %@ to toggle",packKey],366,263,13,blue);
    else if (item->packKind==CloakingPack) label([NSString stringWithFormat:@"Cloak Pack   /   %@ to toggle",packKey],366,263,13,blue);
    else if (item->packKind==ShieldPack) label([NSString stringWithFormat:@"Shield Pack   /   %@ to toggle",packKey],366,263,13,blue);
    else if (item->pack[1]) label([NSString stringWithFormat:@"%@   /   Visual only",@(item->packName)],366,263,13,blue);
    NSString *missing=@"UNAVAILABLE WEAPONS";
    if (!_cursor || item->omitted[0]) label(_cursor?missing:@"PRACTICE MODE",366,285,12,muted);
    NSString *note=_cursor?@(item->omitted):@"Scout movement with all available weapons.";
    [note drawInRect:NSMakeRect(366,307,310,60) withAttributes:@{
        NSFontAttributeName:[NSFont systemFontOfSize:14],NSForegroundColorAttributeName:muted}];
    box(24,375,652,1,[muted colorWithAlphaComponent:0.4]);
    label(@"↑ ↓  Browse",24,394,13,muted);
    label(@"RETURN  Queue for next station visit",173,394,13,blue);
    label(@"ESC  Cancel",578,394,13,muted);
}
@end
