datablock ExplosionData(RailExplosion)
{
   explosionShape = "disc_explosion.dts";
   soundProfile = discExpSound;
   faceViewer = true;
   explosionScale = "0.5 0.5 0.5";
};

datablock LinearProjectileData(RailProjectile) : DiscProjectile
{
   directDamage = 0.75;
   directDamageType = $DamageType::Disc;
   hasDamageRadius = false;
   dryVelocity = 1500;
   wetVelocity = 1500;
   explosion = "RailExplosion";
};

datablock ItemData(RailAmmo)
{
   className = Ammo;
   catagory = "Ammo";
   shapeFile = "ammo_disc.dts";
   mass = 1;
   elasticity = 0.2;
   friction = 0.6;
   pickupRadius = 2;
   pickUpName = "some rail slugs";
};

datablock ShapeBaseImageData(RailgunImage) : DiscImage
{
   shapeFile = "weapon_sniper.dts";
   item = Railgun;
   ammo = RailAmmo;
   projectile = RailProjectile;
   projectileType = LinearProjectile;
   stateTimeoutValue[3] = 2.5;
};

datablock ItemData(Railgun)
{
   className = Weapon;
   catagory = "Spawn Items";
   shapeFile = "weapon_sniper.dts";
   image = RailgunImage;
   mass = 1;
   elasticity = 0.2;
   friction = 0.6;
   pickupRadius = 2;
   pickUpName = "a railgun";
};
