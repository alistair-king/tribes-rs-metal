// Three independent projectiles from one trigger pull.
package ShotgunMod
{
   function DiscImage::onFire(%data, %obj, %slot)
   {
      for (%i = 0; %i < 3; %i++)
         %shot = Parent::onFire(%data, %obj, %slot);
      return %shot;
   }
};
activatePackage(ShotgunMod);
